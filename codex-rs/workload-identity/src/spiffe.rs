//! Acquires JWT-SVIDs from a local SPIFFE Workload API without persisting credentials.
//! 从本地 SPIFFE 工作负载 API 获取 JWT-SVID，且不持久化凭据。

use std::path::PathBuf; // 引入拥有所有权的路径类型。
use std::time::Duration; // 引入时间间隔类型。

use base64::Engine; // 引入 Base64 编码引擎 trait。
use serde::Deserialize; // 引入反序列化 trait。
use spiffe::SpiffeId; // 引入 SPIFFE ID 类型。
use spiffe::transport::Endpoint; // 引入 SPIFFE 传输端点类型。
use tonic::codegen::http::uri::PathAndQuery; // 引入 URI 路径与查询类型。
use tonic::metadata::MetadataValue; // 引入 gRPC 元数据值类型。
use url::Url; // 引入 URL 类型。

use crate::WorkloadIdentityError; // 引入工作负载身份错误类型。
use crate::assertion::validate_assertion; // 引入断言校验函数。

const REQUEST_TIMEOUT: Duration = Duration::from_secs(10); // 定义请求超时时间为 10 秒。

/// Validated, process-owned settings for local SPIFFE JWT-SVID acquisition.
/// 用于本地 SPIFFE JWT-SVID 获取的、经校验的进程自有设置。
#[derive(Clone, Debug, PartialEq, Eq)] // 派生克隆、调试和相等比较能力。
pub struct SpiffeWorkloadApi { // 定义 SPIFFE 工作负载 API 结构体。
    endpoint: Endpoint, // 工作负载 API 端点。
    audience: String, // 请求的受众。
    spiffe_id: Option<SpiffeId>, // 可选的期望 SPIFFE ID。
}

impl SpiffeWorkloadApi { // 为 SPIFFE 工作负载 API 实现方法。
    pub fn new( // 定义构造 SPIFFE 工作负载 API 的函数。
        endpoint: &str, // 端点字符串。
        audience: String, // 受众。
        spiffe_id: Option<String>, // 可选的期望 SPIFFE ID。
    ) -> Result<Self, WorkloadIdentityError> { // 返回构造结果。
        if !cfg!(unix) { // 如果不是 Unix 平台。
            return Err(WorkloadIdentityError::UnsupportedSpiffePlatform); // 返回不支持的平台错误。
        }
        let Endpoint::Unix(path) = // 解析端点并要求为 Unix 套接字。
            Endpoint::parse(endpoint).map_err(|_| WorkloadIdentityError::InvalidSpiffeEndpoint)? // 解析失败返回无效端点错误。
        else { // 如果端点不是 Unix 套接字。
            return Err(WorkloadIdentityError::InvalidSpiffeEndpoint); // 返回无效端点错误。
        };
        // The SPIFFE client leaves URI escapes in the path. Decode them before connecting.
        // SPIFFE 客户端会在路径中保留 URI 转义，连接前需先解码。
        let path: PathBuf = Url::parse(&format!("file://{}", path.display())) // 构造文件 URL 以解码转义。
            .ok()
            .and_then(|url| url.to_file_path().ok()) // 转换为文件路径。
            .filter(|path| !path.as_os_str().as_encoded_bytes().contains(&0)) // 过滤包含空字节的路径。
            .ok_or(WorkloadIdentityError::InvalidSpiffeEndpoint)?; // 解码失败返回无效端点错误。
        if audience.trim().is_empty() || audience.contains('\0') { // 如果受众为空或包含空字节。
            return Err(WorkloadIdentityError::InvalidSpiffeAudience); // 返回无效受众错误。
        }
        let spiffe_id = spiffe_id // 处理可选期望 SPIFFE ID。
            .map(SpiffeId::try_from) // 解析为 SPIFFE ID。
            .transpose() // 转换可选结果类型。
            .map_err(|_| WorkloadIdentityError::InvalidSpiffeId)?; // 解析失败返回无效 SPIFFE ID 错误。
        Ok(Self { // 返回构造结果。
            endpoint: Endpoint::Unix(path), // 存储解码后的端点。
            audience, // 存储受众。
            spiffe_id, // 存储期望 SPIFFE ID。
        })
    }

    pub(crate) async fn fetch_assertion(&self) -> Result<String, WorkloadIdentityError> { // 定义异步获取断言的函数。
        tokio::time::timeout(REQUEST_TIMEOUT, async { // 在超时限制内执行异步块。
            // Reconnect on each exchange so an agent restart cannot leave a stale channel.
            // 每次交换都重新连接，避免代理重启后留下失效通道。
            let channel = spiffe::transport::connect(&self.endpoint) // 连接工作负载 API。
                .await
                .map_err(|_| WorkloadIdentityError::SpiffeUnavailable)?; // 连接失败返回不可用错误。
            let mut client = tonic::client::Grpc::new(channel); // 创建 gRPC 客户端。
            client
                .ready()
                .await
                .map_err(|_| WorkloadIdentityError::SpiffeUnavailable)?; // 等待客户端就绪。
            let mut request = tonic::Request::new(JwtRequest { // 构造 JWT SVID 请求。
                audience: vec![self.audience.clone()], // 设置受众。
                spiffe_id: self // 设置期望 SPIFFE ID。
                    .spiffe_id
                    .as_ref()
                    .map(ToString::to_string) // 转为字符串。
                    .unwrap_or_default(), // 未设置则为空。
            });
            request
                .metadata_mut()
                .insert("workload.spiffe.io", MetadataValue::from_static("true")); // 插入 SPIFFE 元数据头。
            let response: tonic::Response<JwtResponse> = client // 发起一元调用。
                .unary(
                    request, // 请求。
                    PathAndQuery::from_static("/SpiffeWorkloadAPI/FetchJWTSVID"), // 调用路径。
                    tonic_prost::ProstCodec::default(), // 使用 protobuf 编解码器。
                )
                .await
                // Agent messages may contain credentials. Retain only the gRPC status code.
                // 代理消息可能包含凭据，只保留 gRPC 状态码。
                .map_err(|status| WorkloadIdentityError::SpiffeRejected(status.code()))?; // 映射为拒绝错误。
            self.select_assertion(response.into_inner()) // 从响应中选择断言。
        })
        .await
        .map_err(|_| WorkloadIdentityError::SpiffeUnavailable)? // 超时映射为不可用错误。
    }

    fn select_assertion(&self, response: JwtResponse) -> Result<String, WorkloadIdentityError> { // 定义选择断言的函数。
        let [svid] = response.svids.as_slice() else { // 要求响应中恰好有一个 SVID。
            return Err(if response.svids.len() > 1 { // 如果多于一个。
                WorkloadIdentityError::AmbiguousSpiffeIdentity // 返回歧义身份错误。
            } else {
                WorkloadIdentityError::InvalidAssertion // 否则返回无效断言错误。
            });
        };
        let assertion = validate_assertion(&svid.svid)?; // 校验断言格式。
        let mut parts = assertion.split('.'); // 按点分割 JWT。
        let (Some(_), Some(payload), Some(_), None) = // 要求恰好三段。
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(WorkloadIdentityError::InvalidAssertion); // 段数不符返回无效断言错误。
        };
        // Decode only selection claims. The token endpoint validates JOSE headers, signatures,
        // 只解码用于选择声明的载荷，令牌端点负责校验 JOSE 头部、签名。
        // and expiry; in particular, JWT-SVIDs need not include a kid header.
        // 和过期时间；特别是 JWT-SVID 无需包含 kid 头部。
        let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD // 使用 Base64URL 无填充解码。
            .decode(payload)
            .map_err(|_| WorkloadIdentityError::InvalidAssertion)?; // 解码失败返回无效断言错误。
        let claims: JwtClaims = serde_json::from_slice(&payload) // 解析声明。
            .map_err(|_| WorkloadIdentityError::InvalidAssertion)?; // 解析失败返回无效断言错误。
        let spiffe_id = // 解析主题中的 SPIFFE ID。
            SpiffeId::try_from(claims.sub).map_err(|_| WorkloadIdentityError::InvalidAssertion)?; // 解析失败返回无效断言错误。
        let audience_matches = match claims.aud { // 判断受众是否匹配。
            Audience::Single(audience) => audience == self.audience, // 单个受众直接比较。
            Audience::Multiple(audiences) => audiences.contains(&self.audience), // 多个受众检查包含。
        };
        if !audience_matches // 如果受众不匹配。
            || self
                .spiffe_id
                .as_ref()
                .is_some_and(|expected| expected != &spiffe_id) // 或期望 SPIFFE ID 不匹配。
        {
            return Err(WorkloadIdentityError::InvalidAssertion); // 返回无效断言错误。
        }
        Ok(assertion) // 返回校验通过的断言。
    }
}

#[derive(Deserialize)] // 派生反序列化能力。
struct JwtClaims { // 定义 JWT 声明结构体。
    sub: String, // 主题。
    aud: Audience, // 受众。
}

#[derive(Deserialize)] // 派生反序列化能力。
#[serde(untagged)] // 使用无标签枚举反序列化。
enum Audience { // 定义受众枚举。
    Single(String), // 单个受众。
    Multiple(Vec<String>), // 多个受众。
}

// Only the FetchJWTSVID fields needed for acquisition are represented here.
// 这里只表示获取所需的 FetchJWTSVID 字段。
#[derive(Clone, PartialEq, Eq, prost::Message)] // 派生克隆、相等比较和 protobuf 消息能力。
struct JwtRequest { // 定义 JWT SVID 请求消息。
    #[prost(string, repeated, tag = "1")] // 字段标签为字符串且可重复。
    audience: Vec<String>, // 受众列表。
    #[prost(string, tag = "2")] // 字段标签为字符串。
    spiffe_id: String, // 期望 SPIFFE ID。
}

#[derive(Clone, PartialEq, Eq, prost::Message)] // 派生克隆、相等比较和 protobuf 消息能力。
struct JwtResponse { // 定义 JWT SVID 响应消息。
    #[prost(message, repeated, tag = "1")] // 字段标签为消息且可重复。
    svids: Vec<JwtSvid>, // SVID 列表。
}

#[derive(Clone, PartialEq, Eq, prost::Message)] // 派生克隆、相等比较和 protobuf 消息能力。
struct JwtSvid { // 定义单个 JWT SVID 消息。
    #[prost(string, tag = "2")] // 字段标签为字符串。
    svid: String, // SVID 令牌。
}