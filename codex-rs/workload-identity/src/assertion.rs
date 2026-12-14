use std::path::Path; // 引入路径类型。

use tokio::io::AsyncReadExt; // 引入异步读取扩展 trait。

use crate::AssertionSource; // 引入断言来源类型。
use crate::WorkloadIdentityError; // 引入工作负载身份错误类型。

const MAX_ASSERTION_BYTES: u64 = 16 * 1024; // 定义断言最大字节数为 16 KiB。

impl AssertionSource { // 为断言来源实现方法。
    pub(crate) async fn acquire(&self) -> Result<String, WorkloadIdentityError> { // 定义异步获取断言的函数。
        match self { // 按来源类型分支处理。
            Self::File(path) => read_assertion(path).await, // 从文件读取断言。
            Self::Spiffe(source) => source.fetch_assertion().await, // 从 SPIFFE 来源拉取断言。
        }
    }
}

/// Reopens the assertion file for each exchange so its owner can rotate the credential.
/// 每次交换都重新打开断言文件，以便其所有者轮换凭据。
pub(crate) async fn read_assertion(path: &Path) -> Result<String, WorkloadIdentityError> { // 定义异步读取断言文件的函数。
    let file = tokio::fs::File::open(path).await.map_err(|source| { // 异步打开文件并映射错误。
        WorkloadIdentityError::AssertionFile { // 构造断言文件错误。
            path: path.to_path_buf(), // 记录文件路径。
            source: source.into(), // 转换底层 I/O 错误。
        }
    })?;
    let mut bytes = Vec::new(); // 创建字节缓冲区。
    file.take(MAX_ASSERTION_BYTES + 1) // 限制最多读取上限加一的字节数。
        .read_to_end(&mut bytes) // 异步读到缓冲区末尾。
        .await
        .map_err(|source| WorkloadIdentityError::AssertionFile { // 读取错误映射为断言文件错误。
            path: path.to_path_buf(), // 记录文件路径。
            source: source.into(), // 转换底层 I/O 错误。
        })?;
    if bytes.len() as u64 > MAX_ASSERTION_BYTES { // 如果超过最大字节数。
        return Err(WorkloadIdentityError::AssertionTooLarge); // 返回断言过大错误。
    }
    let assertion =
        String::from_utf8(bytes).map_err(|_| WorkloadIdentityError::InvalidAssertion)?; // 将字节转为 UTF-8 字符串，失败则返回无效断言错误。
    validate_assertion(&assertion) // 校验并返回断言。
}

pub(crate) fn validate_assertion(assertion: &str) -> Result<String, WorkloadIdentityError> { // 定义校验断言的函数。
    if assertion.len() as u64 > MAX_ASSERTION_BYTES { // 如果断言超过最大字节数。
        return Err(WorkloadIdentityError::AssertionTooLarge); // 返回断言过大错误。
    }
    let assertion = assertion.trim(); // 去除首尾空白。
    if assertion.is_empty() || assertion.as_bytes().contains(&0) { // 如果为空或包含空字节。
        return Err(WorkloadIdentityError::InvalidAssertion); // 返回无效断言错误。
    }
    Ok(assertion.to_string()) // 返回校验后的断言字符串。
}