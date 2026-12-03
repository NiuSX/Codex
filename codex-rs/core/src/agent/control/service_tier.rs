//! Shares the root user's selected routing tier across the entire agent tree.
//! 在整棵代理树内共享根用户选择的路由档位。

use super::LocalAgentControl;
use std::sync::Arc;

impl LocalAgentControl {
    /// 返回根用户当前选择的路由档位，整棵树共享。
    pub(crate) fn root_service_tier(&self) -> Option<String> {
        self.runtime
            .root_service_tier
            .load_full()
            .map(|service_tier| (*service_tier).clone())
    }

    /// 写入根用户的路由档位，不改动各个子会话。
    pub(crate) fn set_root_service_tier(&self, service_tier: Option<String>) {
        self.runtime
            .root_service_tier
            .store(service_tier.map(Arc::new));
    }
}
