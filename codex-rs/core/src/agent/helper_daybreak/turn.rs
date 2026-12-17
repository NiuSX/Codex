//! 在原生子代理（native helper）的回合开始前，解析一次其已保存的 Daybreak 选择。
//! 之后已解析的回合程序会随普通请求与压缩（compaction）请求一起传递。

use super::Enrollment;                                     // 登记类型（用于判断是否为 NativeHelper）
use super::SavedIntent;                                    // 已保存的意图（owner + choice）
use super::eligible_owner;                                 // 获取符合条件的所有者（AuthOwner）
use super::saved_choice;                                   // 获取已保存的 Daybreak 选择
use crate::session::session::Session;                      // 会话
use crate::session::turn_context::TurnContext;             // 回合上下文
use codex_features::Feature;                               // 特性开关
use codex_login::AuthOwner;                                // 认证所有者（账户标识）
use codex_protocol::error::CodexErr;                       // 错误类型
use codex_protocol::error::Result as CodexResult;          // 结果类型别名
use codex_protocol::openai_models::ModelInfo;              // 模型信息
use codex_protocol::openai_models::SavedDaybreakChoice;    // 已保存的 Daybreak 选择
use codex_protocol::turn_input::CyberAccessProgram;        // 网络访问程序（Daybreak/Standard 等）

/// 账户变更时返回的错误信息。
const ACCOUNT_CHANGED: &str =
    "The account for this subagent's saved Daybreak choice has changed. Start a new subagent.";

/// 隐式程序（implicit program）始终绑定到选择它的那个账户。
///
/// 内部元组含义：
/// - 第一个字段：`Result<AuthOwner, String>`，成功时为绑定的所有者，失败时为错误信息；
/// - 第二个字段：账户变更时使用的错误文案（`&'static str`），便于在 `validate` 时复用。
pub(crate) struct SavedProgramResolution(Result<AuthOwner, String>, &'static str);

impl SavedProgramResolution {
    /// 构造解析结果：传入绑定结果与账户变更错误文案。
    pub(crate) fn new(owner: Result<AuthOwner, String>, account_changed: &'static str) -> Self {
        Self(owner, account_changed)
    }

    /// 校验该解析结果是否仍然有效。
    ///
    /// - `Ok(owner)` 且 `owner.is_current()`：有效，返回 `Ok(())`；
    /// - `Ok(owner)` 但账户已不是当前账户：返回 `InvalidRequest`，附账户变更文案；
    /// - `Err(error)`：透传原始错误，包装为 `InvalidRequest`。
    pub(crate) fn validate(&self) -> CodexResult<()> {
        match &self.0 {
            Ok(owner) if owner.is_current() => Ok(()),
            Ok(_) => Err(CodexErr::InvalidRequest(self.1.to_owned())),
            Err(error) => Err(CodexErr::InvalidRequest(error.clone())),
        }
    }
}

/// 获取用于 spawn 的显式程序。
///
/// 若回合中已存在 `SavedProgramResolution`（说明走的是保存意图解析路径），
/// 则认为没有显式程序，返回 `None`；否则返回回合当前的 `cyber_access_program`。
///
/// 子代理（helper）会自动从已保存意图解析选择，因此该函数用于区分
/// “真正显式指定的程序”与“由保存意图解析出的程序”。
pub(crate) fn explicit_program_for_spawn(turn: &TurnContext) -> Option<CyberAccessProgram> {
    if turn
        .extension_data
        .get::<SavedProgramResolution>()
        .is_some()
    {
        None
    } else {
        turn.cyber_access_program
    }
}

/// 准入时（admission）捕获的聊天账户，在准备新回合之前获取。
pub(crate) struct HelperTurnAdmission(pub(crate) AuthOwner);

impl HelperTurnAdmission {
    /// 从会话中捕获准入账户。
    ///
    /// 仅当线程登记类型为 `NativeHelper` 时才返回 `Some`：
    /// - 优先取当前符合条件的账户所有者；
    /// - 若没有，则回退到继承的 `SavedIntent` 中的所有者（前提是该所有者已失效，
    ///   即 `!inherited.owner.is_current()`）。
    pub(crate) fn capture(session: &Session) -> Option<Self> {
        // 读取线程登记信息；若不存在则返回 None。
        let enrollment = session.services.thread_extension_data.get::<Enrollment>()?;
        // 只有原生子代理才需要本准入逻辑。
        if *enrollment != Enrollment::NativeHelper {
            return None;
        }
        // 优先取当前符合条件的账户所有者；否则尝试从继承意图中回退。
        eligible_owner(session)
            .or_else(|| {
                let inherited = session
                    .services
                    .thread_extension_data
                    .get::<SavedIntent>()?;
                // 仅当继承的 owner 已不是当前账户时，才把它作为“账户变更”的依据。
                (!inherited.owner.is_current()).then(|| inherited.owner.clone())
            })
            .map(Self)
    }

    /// 为新回合捕获并应用保存的意图（Daybreak 选择）。
    ///
    /// 步骤：
    /// 1. 若配置/特性/provider 不支持 Daybreak，则直接返回（不做任何处理）；
    /// 2. 读取已保存的选择：
    ///    - `Ok(Some(enabled))`：构造选择，owner 使用准入时捕获的账户；
    ///    - `Ok(None)`：回退到继承的 `SavedIntent`；若没有则返回；
    ///    - `Err(_)` 且回合已有显式程序：忽略错误直接返回（显式优先）；
    ///    - `Err(error)`：保留错误，owner 使用准入账户；
    /// 3. 若回合尚无显式程序，则进行账户一致性校验并解析程序，
    ///    将解析结果写入 `SavedProgramResolution`；
    /// 4. 最后把意图（choice + owner）写入回合扩展数据，供后续复用。
    pub(crate) async fn capture_intent(&self, session: &Session, turn: &mut TurnContext) {
        // 配置或 provider 不支持 Daybreak 时直接返回。
        if !turn
            .config
            .features
            .enabled(Feature::DaybreakProgramPropagation)
            || turn.config.model_provider_id != codex_model_provider_info::OPENAI_PROVIDER_ID
            || !codex_model_provider::provider_uses_first_party_auth_path(turn.provider.info())
            || !turn
                .config
                .model_provider
                .supports_cyber_access_programs(&turn.config.model_provider_id)
        {
            return;
        }
        // 读取已保存选择，并决定使用的 choice 与 owner。
        let (choice, owner) = match saved_choice(session).await {
            // 存在已保存选择：使用它，owner 为准入时捕获的账户。
            Ok(Some(enabled)) => (Ok(SavedDaybreakChoice::from(Some(enabled))), self.0.clone()),
            // 没有已保存选择：回退到继承的 SavedIntent。
            Ok(None) => {
                let Some(inherited) = session.services.thread_extension_data.get::<SavedIntent>()
                else {
                    return;
                };
                (inherited.choice.clone(), inherited.owner.clone())
            }
            // 读取出错但回合已有显式程序：显式路径优先，直接返回。
            Err(_) if turn.cyber_access_program.is_some() => return,
            // 其他读取错误：保留错误，owner 为准入账户。
            Err(error) => (Err(error), self.0.clone()),
        };
        // 仅在回合尚无显式程序时才解析保存的程序。
        if turn.cyber_access_program.is_none() {
            // 账户一致性校验 + 程序解析。
            let resolution = if owner != self.0 || eligible_owner(session).as_ref() != Some(&self.0)
            {
                // 账户不一致或当前账户已失效 → 账户变更错误。
                Err(ACCOUNT_CHANGED.to_owned())
            } else {
                // 账户一致：根据选择解析程序（Err 时短路透传）。
                choice.clone().and_then(|choice| {
                    select_program(turn.model_info(), choice, SavedProgramContext::Helper)
                })
            };
            // 成功时把程序写入回合并绑定 owner；失败时为 None。
            let bound_owner = resolution.map(|program| {
                turn.cyber_access_program = program;
                owner.clone()
            });
            // 记录解析结果，供后续 validate 与显式/隐式判断使用。
            turn.extension_data
                .insert(SavedProgramResolution::new(bound_owner, ACCOUNT_CHANGED));
        }
        // 将意图写入回合扩展数据，供后续回合复用与追踪。
        turn.extension_data.insert(SavedIntent { choice, owner });
    }
}

/// 程序选择所处的上下文，用于决定错误恢复提示文案。
pub(crate) enum SavedProgramContext {
    /// 子代理（helper）上下文。
    Helper,
    /// 目标（goal）上下文。
    Goal,
}

/// 根据模型信息、已保存选择与上下文，解析出具体程序。
///
/// 返回：
/// - `Ok(Some(program))`：成功解析到程序；
/// - `Ok(None)`：模型不提供任何访问程序，或选择为 `Unset` 且无匹配项，保持隐式选择；
/// - `Err(msg)`：选择与模型能力不兼容，返回带恢复建议的错误信息。
pub(crate) fn select_program(
    model: &ModelInfo,
    choice: SavedDaybreakChoice,
    context: SavedProgramContext,
) -> Result<Option<CyberAccessProgram>, String> {
    // 模型未声明任何可用访问程序：保持隐式选择（返回 Ok(None)）。
    let Some(programs) = model.available_access_programs.as_ref() else {
        return Ok(None);
    };
    // 根据保存的选择从可用程序中选择。
    let selected = programs.select_saved(choice);
    // 若未能选到程序，则根据选择与上下文给出针对性错误或保持隐式。
    if selected.is_none() {
        match choice {
            // 选择为 On，但模型未声明任何 Daybreak 能力 → 报错并给出恢复建议。
            SavedDaybreakChoice::On if !programs.cyber.is_empty() => {
                let recovery = match context {
                    SavedProgramContext::Helper => {
                        "Turn Daybreak off or choose a compatible model."
                    }
                    SavedProgramContext::Goal => {
                        "Turn Daybreak off and start a new Goal to apply the change, or choose a compatible model."
                    }
                };
                return Err(format!(
                    "Model {} does not advertise Daybreak support. {recovery}",
                    model.slug
                ));
            }
            // 选择为 Off，但模型无法切换到 Standard → 报错。
            SavedDaybreakChoice::Off => {
                return Err(format!(
                    "Model {} does not advertise Standard. Choose a model that supports turning Daybreak off.",
                    model.slug
                ));
            }
            // On（但 cyber 为空）或 Unset：保持隐式选择，不报错。
            SavedDaybreakChoice::On | SavedDaybreakChoice::Unset => {}
        }
    }
    Ok(selected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use codex_protocol::openai_models::ModelAccessPrograms;

    /// 测试：当模型缺少元数据且选择为 Unset 时，应保持隐式选择（返回 Ok(None)）。
    #[test]
    fn missing_metadata_and_unset_choice_preserve_implicit_selection() {
        // 取一个内置模型并清空其可用访问程序元数据。
        let mut model = codex_models_manager::bundled_models_response()
            .unwrap()
            .models
            .remove(0);
        model.available_access_programs = None;
        // 定义便捷选择函数，固定使用 Helper 上下文。
        let select =
            |model: &ModelInfo, choice| select_program(model, choice, SavedProgramContext::Helper);
        // 无元数据时，Off 也应返回 Ok(None)（保持隐式）。
        assert_eq!(select(&model, SavedDaybreakChoice::Off), Ok(None));
        // 遍历两种 cyber 列表（空 与 仅 DaybreakRed）。
        for cyber in [vec![], vec![CyberAccessProgram::DaybreakRed]] {
            model.available_access_programs = Some(ModelAccessPrograms {
                cyber,
                daybreak_availability: Default::default(),
            });
            // Unset 应保持隐式选择。
            assert_eq!(select(&model, SavedDaybreakChoice::Unset), Ok(None));
            // Off 但模型未声明 Standard 时应报错，且错误信息包含提示。
            assert!(
                select(&model, SavedDaybreakChoice::Off)
                    .unwrap_err()
                    .contains("does not advertise Standard")
            );
        }
    }
}