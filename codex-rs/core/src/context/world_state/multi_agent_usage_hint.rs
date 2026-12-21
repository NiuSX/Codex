// 引入上一节状态类型
use super::PreviousSectionState;
// 引入节转换类型
use super::SectionTransition;
// 引入世界状态哈希类型
use super::WorldStateHash;
// 引入世界状态节 trait
use super::WorldStateSection;
// 引入世界状态更新类型
use super::WorldStateUpdate;
// 引入带上下文用户片段 trait
use crate::context::ContextualUserFragment;
// 引入多代理角色指令类型
use crate::context::MultiAgentRoleInstructions;
// 引入内容条目元数据类型
use codex_protocol::models::ContentItemMetadata;
// 引入内容条目命名空间类型
use codex_protocol::models::ContentItemNamespace;

/// 当前对模型可见的已配置或模型拥有的多代理指令。
#[derive(Clone, Debug)]
pub(crate) struct MultiAgentUsageHintState {
    // 多代理角色指令
    instructions: MultiAgentRoleInstructions,
    // 指令指纹哈希，供其他节引用
    pub(super) fingerprint: WorldStateHash,
    // 可选内容命名空间
    namespace: Option<ContentItemNamespace>,
}

// 多代理使用提示状态实现块
impl MultiAgentUsageHintState {
    // 从指令构造状态并计算指纹
    pub(crate) fn new(instructions: MultiAgentRoleInstructions) -> Self {
        let fingerprint = WorldStateHash::from_fragment(&instructions);
        Self {
            instructions,
            fingerprint,
            namespace: None,
        }
    }

    // 设置内容命名空间
    pub(crate) fn with_namespace(mut self, namespace: ContentItemNamespace) -> Self {
        self.namespace = Some(namespace);
        self
    }
}

// 为多代理使用提示状态实现世界状态节 trait
impl WorldStateSection for MultiAgentUsageHintState {
    // 节标识常量
    const ID: &'static str = "multi_agent_usage_hint";
    // 快照类型为哈希值
    type Snapshot = WorldStateHash;

    // 通过比较渲染文本识别当前指令的旧版片段
    fn matches_current_legacy_fragment(&self, role: &str, text: &str) -> bool {
        role == self.instructions.role()
            && text == self.instructions.render().into_text().unwrap_or_default()
    }

    // 渲染与上一快照的差异，仅在指纹变化时输出
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
    ) -> SectionTransition<Self::Snapshot> {
        // 根据上一状态决定是否输出片段
        let fragment: Option<super::WorldStateFragment> = match previous {
            // 指纹未变时无需更新
            PreviousSectionState::Known(previous) if previous == &self.fingerprint => {
                return (None, Vec::new());
            }
            // 上一状态未知时不输出片段
            PreviousSectionState::Unknown => None,
            // 首次出现或指纹变化时输出带工具元数据的片段
            PreviousSectionState::Known(_) | PreviousSectionState::Absent => {
                Some(Box::new(self.instructions.clone().with_metadata(
                    ContentItemMetadata::tool(self.namespace.clone()),
                )))
            }
        };
        (
            Some(self.fingerprint.clone()),
            WorldStateUpdate::optional_standalone_boxed_fragment(fragment),
        )
    }
}