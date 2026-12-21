//! 用于独立的模型变更与指令变更的单个模型上下文片段。

// 引入带上下文用户片段 trait
use super::ContextualUserFragment;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;

// 替换提示：以下指令将替换先前的基指令
const REPLACEMENT_NOTICE: &str =
    "The following instructions replace the previous base instructions:";
// 移除提示：先前的基指令不再适用，且无替换指令生效
const REMOVAL_NOTICE: &str =
    "The previous base instructions no longer apply. No replacement base instructions are active.";

// 模型指令片段，持有可选的模型名与指令
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ModelInstructions {
    // 可选的模型名
    pub(crate) model: Option<String>,
    /// None 表示指令不变；Some 表示替换指令，包括空值。
    pub(crate) instructions: Option<String>,
}

// 为模型指令实现带上下文用户片段 trait
impl ContextualUserFragment for ModelInstructions {
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("model.instructions".to_string())
    }

    // 返回角色为 developer
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 返回模型指令的类型标记
    fn type_markers() -> (&'static str, &'static str) {
        ("<model_instructions>", "</model_instructions>")
    }

    // 根据模型与指令选项组装正文内容
    fn body(&self) -> ContentItem {
        let mut body = String::from("\n");
        // 有模型名时输出当前模型说明
        if let Some(model) = &self.model {
            body.push_str(&format!("The current model is {model}.\n"));
        }
        // 按指令选项输出替换提示、移除提示或保持不变
        match &self.instructions {
            Some(instructions) if instructions.is_empty() => {
                body.push_str(REMOVAL_NOTICE);
                body.push('\n');
            }
            Some(instructions) => {
                body.push_str(&format!("{REPLACEMENT_NOTICE}\n\n{instructions}\n"));
            }
            None => {}
        }
        input_text(body)
    }
}