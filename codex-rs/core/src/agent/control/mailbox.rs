//! Retains queue-only mail while local sessions are unloaded.
//! Eviction transfers mail before releasing the recipient's residency guard.
//!
//! 在本地会话未加载期间保留仅入队（queue-only）的邮件。
//! 逐出（eviction）会在释放接收方常驻守卫之前转移邮件。

use crate::PendingAgentMessage;
use crate::agent_communication::PENDING_MAILBOX_MESSAGES;
use codex_diagnostics::GaugeGuard;
use codex_protocol::ThreadId;
use codex_protocol::error::CodexErr;
use codex_protocol::error::Result;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::PoisonError;
use tokio::sync::watch;

/// 邮箱集合：以 Mutex 包裹 Option<HashMap>，
/// 其中 None 表示运行时正在关闭、不再接受新邮件。
pub(super) struct Mailboxes(Mutex<Option<HashMap<ThreadId, Mailbox>>>);

impl Default for Mailboxes {
    fn default() -> Self {
        // 默认初始化为 Some(空 map)，即处于可接收状态。
        Self(Mutex::new(Some(HashMap::new())))
    }
}

/// 单个代理的邮箱：保存待处理邮件与"是否有邮件"的 watch 通知源。
#[derive(Default)]
struct Mailbox {
    /// 待处理的邮件列表。
    pending: Vec<StoredMail>,
    /// 用于通知观察者邮箱是否非空的 watch 发送端。
    state: watch::Sender<bool>,
}

/// 存储的邮件：包含可选 ID、通信内容与诊断用的计量守卫。
struct StoredMail {
    /// 邮件 ID；仅在逐出转移等场景下存在。
    id: Option<String>,
    /// 待投递的代理消息。
    communication: PendingAgentMessage,
    /// 诊断计量守卫，drop 时自动更新邮件计数指标。
    _diagnostics_guard: GaugeGuard,
}

impl Mailboxes {
    /// 将邮件入队到指定代理的邮箱。
    pub(super) fn enqueue(
        &self,
        agent: ThreadId,
        id: Option<String>,
        messages: Vec<PendingAgentMessage>,
    ) -> Result<()> {
        // 获取锁；即使发生锁中毒也继续使用内部数据。
        let mut mailboxes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mailbox = mailboxes
            .as_mut()
            // None 表示运行时正在关闭，拒绝入队。
            .ok_or_else(|| CodexErr::InvalidRequest("agent runtime is shutting down".into()))?
            .entry(agent)
            .or_default();
        // 将消息包装为 StoredMail，并各自登记一个诊断计量守卫。
        let mail = messages.into_iter().map(|communication| StoredMail {
            id: id.clone(),
            communication,
            _diagnostics_guard: PENDING_MAILBOX_MESSAGES.track(),
        });
        if id.is_some() {
            // 有 ID 的邮件追加到队尾。
            mailbox.pending.extend(mail);
        } else {
            // Mail returned by eviction predates results published while its writer closed.
            // 由逐出返回的邮件，其产生时间早于其写入方关闭期间发布的结果，故插入到队首。
            mailbox.pending.splice(..0, mail);
        }
        // 更新邮箱非空状态，通知观察者。
        mailbox.state.send_replace(!mailbox.pending.is_empty());
        Ok(())
    }

    /// 取出指定代理邮箱中所有满足 `accept` 条件的邮件。
    pub(super) fn take(
        &self,
        agent: ThreadId,
        accept: impl Fn(&PendingAgentMessage) -> bool,
    ) -> Vec<PendingAgentMessage> {
        let mut mailboxes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // 邮箱不存在或运行时已关闭时，返回空列表。
        let Some(mailbox) = mailboxes
            .as_mut()
            .and_then(|mailboxes| mailboxes.get_mut(&agent))
        else {
            return Vec::new();
        };
        // 取出全部待处理邮件，并重置邮箱状态为非空判定。
        let pending = std::mem::take(&mut mailbox.pending);
        mailbox.state.send_if_modified(std::mem::take);
        // 先释放锁，后续过滤与回调可能耗时或产生副作用。
        drop(mailboxes);
        pending
            .into_iter()
            .filter(|mail| accept(&mail.communication))
            .map(|mail| {
                // Mail transferred during eviction was already received by the old session.
                // 逐出期间转移的邮件已被旧会话接收，故此处补发一次"接收"事件。
                if let Some(id) = mail.id {
                    crate::agent_communication::emit_agent_communication_receive(&id);
                }
                mail.communication
            })
            .collect()
    }

    /// 订阅指定代理邮箱的状态变化，返回 watch 接收端。
    pub(super) fn watch(&self, agent: ThreadId) -> watch::Receiver<bool> {
        let mut mailboxes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match mailboxes.as_mut() {
            Some(mailboxes) => {
                // Private delegates and cancelled startups can stop without explicit removal.
                // Retain unread mail and live subscriptions, but reclaim abandoned empty entries.
                // 私有委托与已取消的启动可能未经显式移除就停止。
                // 保留未读邮件与活跃订阅，但回收被遗弃的空条目。
                mailboxes.retain(|_, mailbox| {
                    !mailbox.pending.is_empty() || mailbox.state.receiver_count() != 0
                });
                mailboxes.entry(agent).or_default().state.subscribe()
            }
            // 运行时已关闭：返回一个初始值为 false 的接收端。
            None => watch::channel(/*init*/ false).1,
        }
    }

    /// 移除指定代理的邮箱。
    pub(super) fn remove(&self, agent: ThreadId) {
        // Dropping pending mail can run extension destructors. Release the lock first.
        // 丢弃待处理邮件可能触发扩展的析构函数，因此先释放锁。
        let mailbox = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
            .and_then(|mailboxes| mailboxes.remove(&agent));
        drop(mailbox);
    }

    /// 关闭全部邮箱：通知所有观察者并丢弃待处理邮件。
    pub(super) fn close(&self) {
        // Detach under the lock, then notify readers and drop pending mail outside it.
        // 在持锁状态下取出整个 map，随后在锁外通知读者并丢弃待处理邮件。
        let mailboxes = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(mailboxes) = mailboxes {
            for mailbox in mailboxes.values() {
                // 将状态置为 false，通知所有观察者邮箱已关闭/为空。
                mailbox.state.send_replace(false);
            }
        }
    }
}