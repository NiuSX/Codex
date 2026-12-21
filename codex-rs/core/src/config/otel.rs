// 引入有序映射类型
use std::collections::BTreeMap;
// 引入哈希映射类型
use std::collections::HashMap;
// 引入展示 trait
use std::fmt::Display;

// 引入默认 OTEL 环境常量
use codex_config::types::DEFAULT_OTEL_ENVIRONMENT;
// 引入 OTEL 配置类型
use codex_config::types::OtelConfig;
// 引入 OTEL TOML 配置类型
use codex_config::types::OtelConfigToml;
// 引入 OTEL 导出器类型
use codex_config::types::OtelExporterKind;

// 将 TOML 配置解析为最终 OTEL 配置
pub(crate) fn resolve_config(
    config: OtelConfigToml,
    startup_warnings: &mut Vec<String>,
) -> OtelConfig {
    // 是否记录用户提示，默认关闭
    let log_user_prompt = config.log_user_prompt.unwrap_or(false);
    // 环境名，未指定时使用默认值
    let environment = config
        .environment
        .unwrap_or_else(|| DEFAULT_OTEL_ENVIRONMENT.to_string());
    // 通用导出器，未指定时为 None
    let exporter = config.exporter.unwrap_or(OtelExporterKind::None);
    // OTLP HTTP 端点在配置中按信号区分，启用日志导出不应隐式向 /v1/logs 发送 span
    let trace_exporter = config.trace_exporter.unwrap_or(OtelExporterKind::None);
    // 指标导出器，未指定时默认为 Statsig
    let metrics_exporter = config.metrics_exporter.unwrap_or(OtelExporterKind::Statsig);
    // 提供者初始化会安装进程全局 OTEL 状态，此处净化用户可编辑的 trace 元数据
    // 使格式错误的配置以启动警告形式报告而非导致启动失败
    let span_attributes = resolve_span_attributes(config.span_attributes, startup_warnings);
    let tracestate = resolve_tracestate(config.tracestate, startup_warnings);

    // 组装并返回最终 OTEL 配置
    OtelConfig {
        headers_helper: config.headers_helper,
        headers_helper_refresh_interval_ms: config.headers_helper_refresh_interval_ms,
        tool_result: config.tool_result.unwrap_or_default(),
        log_sse_deltas: config.log_sse_deltas.unwrap_or(true),
        log_user_prompt,
        log_agent_responses: config.log_agent_responses.unwrap_or(false),
        log_guardian_assessments: config.log_guardian_assessments.unwrap_or(false),
        environment,
        exporter,
        trace_exporter,
        metrics_exporter,
        span_attributes,
        tracestate,
    }
}

// 校验并过滤 span 属性，剔除无效项并记录警告
fn resolve_span_attributes(
    span_attributes: Option<HashMap<String, String>>,
    startup_warnings: &mut Vec<String>,
) -> HashMap<String, String> {
    // 未配置时返回空映射
    let Some(span_attributes) = span_attributes else {
        return HashMap::new();
    };

    // 收集通过校验的属性
    let mut valid_attributes = HashMap::new();
    for (key, value) in span_attributes {
        // 逐项构造单元素映射以便校验
        let attribute = HashMap::from([(key.clone(), value.clone())]);
        if let Err(err) = codex_otel::validate_span_attributes(&attribute) {
            // 校验失败时记录警告并跳过
            push_invalid_config_warning("otel.span_attributes", err, startup_warnings);
            continue;
        }
        valid_attributes.insert(key, value);
    }

    // 返回有效属性集合
    valid_attributes
}

// 校验并过滤 tracestate，剔除无效成员并记录警告
fn resolve_tracestate(
    tracestate: Option<BTreeMap<String, BTreeMap<String, String>>>,
    startup_warnings: &mut Vec<String>,
) -> BTreeMap<String, BTreeMap<String, String>> {
    // 未配置时返回空映射
    let Some(tracestate) = tracestate else {
        return BTreeMap::new();
    };

    // 收集通过校验的成员
    let mut valid_entries = BTreeMap::new();
    for (member_key, fields) in tracestate {
        // 先校验并过滤成员字段
        let fields = resolve_tracestate_member_fields(&member_key, fields, startup_warnings);
        // 字段全空则跳过该成员
        if fields.is_empty() {
            continue;
        }
        // 校验单个成员是否合法
        if let Err(err) = codex_otel::validate_tracestate_member(&member_key, &fields) {
            push_invalid_config_warning("otel.tracestate", err, startup_warnings);
            continue;
        }
        valid_entries.insert(member_key, fields);
    }

    // 成员各自合法时合并后的 W3C tracestate 头仍可能非法，需在交给提供者前整体校验
    if let Err(err) = codex_otel::validate_tracestate_entries(&valid_entries) {
        push_invalid_config_warning("otel.tracestate", err, startup_warnings);
        // 整体非法时丢弃全部 tracestate
        return BTreeMap::new();
    }

    // 返回有效 tracestate 集合
    valid_entries
}

// 校验并过滤单个 tracestate 成员的字段
fn resolve_tracestate_member_fields(
    member_key: &str,
    fields: BTreeMap<String, String>,
    startup_warnings: &mut Vec<String>,
) -> BTreeMap<String, String> {
    // 收集通过校验的字段
    let mut valid_fields = BTreeMap::new();
    for (field_key, value) in fields {
        // 逐项构造单元素映射以便校验
        let field = BTreeMap::from([(field_key.clone(), value.clone())]);
        if let Err(err) = codex_otel::validate_tracestate_member(member_key, &field) {
            push_invalid_config_warning("otel.tracestate", err, startup_warnings);
            continue;
        }
        valid_fields.insert(field_key, value);
    }
    // 返回有效字段集合
    valid_fields
}

// 记录无效配置警告：写入日志并压入启动警告列表
fn push_invalid_config_warning(
    config_key: &str,
    err: impl Display,
    startup_warnings: &mut Vec<String>,
) {
    // 组装警告信息
    let message = format!("Ignoring invalid `{config_key}` config: {err}");
    // 输出到 tracing 日志
    tracing::warn!("{message}");
    // 追加到启动警告列表
    startup_warnings.push(message);
}