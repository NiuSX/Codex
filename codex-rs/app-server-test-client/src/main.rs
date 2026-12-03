//! app-server 测试客户端的可执行文件入口。

use anyhow::Result;
use tokio::runtime::Builder;

fn main() -> Result<()> {
    let runtime = Builder::new_current_thread().enable_all().build()?;
    runtime.block_on(codex_app_server_test_client::run())
}
