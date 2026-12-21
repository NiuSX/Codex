// 引入配置模式规范化函数
use codex_config::schema::canonicalize;
// 引入生成配置模式 JSON 的函数
use codex_config::schema::config_schema_json;
// 引入写出配置模式的函数
use codex_config::schema::write_config_schema;

// 测试模块：配置模式测试
#[cfg(test)]
#[path = "schema_tests.rs"]
mod tests;