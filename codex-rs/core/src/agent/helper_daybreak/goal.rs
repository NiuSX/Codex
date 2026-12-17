//! 账户绑定的 Daybreak 意图，用于一次存活的目标（goal）生成。

use super::SavedIntent;                                    // 已保存的意图
use super::eligible_owner;                                 // 获取符合条件的所有者（AuthOwner）
use super::saved_choice;                                   // 获取已保存的 Daybreak 选择
use super::turn::SavedProgramContext;                      // 保存的程序上下文（此处为 Goal）
use super::turn::SavedProgramResolution;                   // 保存的程序解析结果（成功/失败）
use super::turn::explicit_program_for_spawn;               // 显式程序（用于 spawn 路径）
use super::turn::select_program;                           // 根据模型信息与选择解析程序
use crate::config::Config;                                 // 配置
use crate::session::session::Session;                      // 会话
use crate::session::turn_context::TurnContext;             // 回合上下文
use codex_features::Feature;                               // 特性开关
use codex_login::AuthOwner;                                // 认证所有者（账户标识）
use codex_protocol::openai_models::SavedDaybreakChoice;    // 已保存的 Daybreak 选择

/// 账户变更时返回的错误信息。
const ACCOUNT_CHANGED: &str =
    "The account for this goal's Daybreak choice has changed. Start a new goal.";

/// 存活目标（live goal）的请求偏好，**不是**一种权限（entitlement）。
/// 只有 Core 能产生这个快照，且它不能被持久化，也不能在账户变更后继续使用。
#[derive(Clone, Debug)]
pub struct GoalDaybreakSnapshot {
    /// 快照绑定的账户所有者；一旦账户变更，此快照即失效。
    owner: AuthOwner,
    /// Daybreak 选择结果：Ok 表示已解析的选择，Err 表示获取选择时的错误信息。
    choice: Result<SavedDaybreakChoice, String>,
}

/// 宿主（Host）挂载的准入对象，在空闲准入（idle admission）时被消费，
/// 绝不会被保存为线程默认值（thread default）。
pub(crate) struct GoalDaybreakAdmission(pub(crate) GoalDaybreakSnapshot);

impl GoalDaybreakSnapshot {
    /// 从会话中捕获已保存的 Daybreak 快照。
    ///
    /// 返回 `None` 的情况：
    /// - 没有符合条件的账户所有者；
    /// - 当前配置不支持 Daybreak；
    /// - 当前 provider 未走第一方认证路径；
    /// - 会话中没有已保存的 Daybreak 选择。
    ///
    /// 若读取已保存选择时出错，则返回一个携带错误信息的 `Err` 快照，
    /// 以便后续在 apply 阶段向调用方暴露该错误。
    pub(crate) async fn capture_saved(session: &Session) -> Option<Self> {
        // 获取符合条件的账户所有者；若不存在则直接返回 None。
        let owner = eligible_owner(session)?;
        // 读取会话配置（异步）。
        let config = session.get_config().await;
        // 配置不支持，或 provider 未使用第一方认证路径时，视为不可用。
        if !supported_config(&config)
            || !codex_model_provider::provider_uses_first_party_auth_path(&session.provider().await)
        {
            return None;
        }
        // 读取已保存的 Daybreak 选择。
        let choice = match saved_choice(session).await {
            // 存在已保存的选择（enabled 为 true/false 之类的值），包装为 Ok。
            Ok(Some(enabled)) => Ok(SavedDaybreakChoice::from(Some(enabled))),
            // 没有已保存的选择：该会话不适用 Daybreak，直接返回 None。
            Ok(None) => return None,
            // 读取出错：保留错误信息，供后续 apply 阶段上报。
            Err(error) => Err(error),
        };
        Some(Self { owner, choice })
    }

    /// 从回合上下文中提取 Daybreak 快照。
    ///
    /// 提取优先级：
    /// 1. 若该回合存在显式程序（explicit program），则本快照不适用，返回 None，
    ///    因为显式选择只由显式续接路径（explicit continuation path）控制。
    /// 2. 若回合扩展数据中已缓存了本快照（例如上一轮 apply 时插入），直接克隆返回。
    /// 3. 否则从 `SavedIntent` 中构造快照（复用其 owner 与 choice）。
    pub(crate) fn from_turn(turn: &TurnContext) -> Option<Self> {
        // 显式选择只由显式续接路径管理，此处不参与。
        if explicit_program_for_spawn(turn).is_some() {
            return None;
        }
        // 若回合中已存在本快照（apply 时写入），直接复用。
        if let Some(snapshot) = turn.extension_data.get::<Self>() {
            return Some(snapshot.as_ref().clone());
        }
        // 否则从已保存的意图中派生快照。
        let intent = turn.extension_data.get::<SavedIntent>()?;
        Some(Self {
            owner: intent.owner.clone(),
            choice: intent.choice.clone(),
        })
    }

    /// 将快照应用到指定的回合上下文。
    ///
    /// 行为：
    /// - 若回合已存在显式程序（`cyber_access_program`），或该回合配置不受支持，
    ///   则不做任何处理，保持 Core 显式请求路径的权威性。
    /// - 否则校验账户是否一致：若账户已变更或当前账户已失效，则解析为
    ///   `ACCOUNT_CHANGED` 错误；否则根据快照中的选择解析程序。
    /// - 将解析结果（成功时设置 `cyber_access_program`，失败时携带错误）写入
    ///   `SavedProgramResolution` 扩展数据，并同时缓存本快照本身。
    pub(crate) fn apply(&self, session: &Session, turn: &mut TurnContext) {
        // 保持 Core 普通显式请求路径的权威性：若已有显式程序则直接返回。
        if turn.cyber_access_program.is_some() || !supported_turn(turn) {
            return;
        }
        // 解析程序：先校验账户绑定，再进行程序选择。
        let resolved =
            // 账户所有者不一致，或当前所有者已失效 → 账户变更错误。
            if eligible_owner(session).as_ref() != Some(&self.owner) || !self.owner.is_current() {
                Err(ACCOUNT_CHANGED.to_owned())
            } else {
                // 账户一致：根据快照中的选择解析程序；若选择本身是 Err，
                // 则直接透传该错误（and_then 在 Err 时短路）。
                self.choice.clone().and_then(|choice| {
                    select_program(turn.model_info(), choice, SavedProgramContext::Goal)
                })
            };
        // 若解析成功，则把程序写入回合，并绑定当前 owner；
        // 若解析失败，则 bound_owner 为 None（不绑定任何程序）。
        let bound_owner = resolved.map(|program| {
            turn.cyber_access_program = program;
            self.owner.clone()
        });
        // 记录解析结果（成功时带绑定的 owner，失败时使用 ACCOUNT_CHANGED 错误文案）。
        turn.extension_data
            .insert(SavedProgramResolution::new(bound_owner, ACCOUNT_CHANGED));
        // 将本快照缓存到回合扩展数据中，供后续 from_turn 复用。
        turn.extension_data.insert(self.clone());
    }
}

/// 判断配置是否支持 Daybreak：
/// - 特性开关 `DaybreakProgramPropagation` 已启用；
/// - 模型 provider 为 OpenAI 第一方；
/// - 该 provider 支持 cyber access programs。
fn supported_config(config: &Config) -> bool {
    config.features.enabled(Feature::DaybreakProgramPropagation)
        && config.model_provider_id == codex_model_provider_info::OPENAI_PROVIDER_ID
        && config
            .model_provider
            .supports_cyber_access_programs(&config.model_provider_id)
}

/// 判断某个回合是否支持 Daybreak：
/// - 配置支持（同 `supported_config`）；
/// - 回合使用的 provider 走第一方认证路径。
fn supported_turn(turn: &TurnContext) -> bool {
    supported_config(&turn.config)
        && codex_model_provider::provider_uses_first_party_auth_path(turn.provider.info())
}