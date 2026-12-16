# Memories

本目录拥有可复用的记忆 crate 和记忆流水线文档。

阶段 1 和阶段 2 的运行时编排仍位于 `codex-core` 的 `codex-rs/core/src/memories/` 下。

## Crate

- `codex-rs/memories/read`（`codex-memories-read`）拥有读取路径：记忆开发者指令注入、记忆引用解析以及读取用量遥测分类。
- `codex-rs/memories/write`（`codex-memories-write`）拥有写入路径：阶段 1 和阶段 2 的提示词渲染、文件系统产物辅助代码、工作区 diff 辅助代码以及扩展资源清理。

## 提示词模板

记忆提示词模板与使用它们的 crate 放在一起：

- 无日期模板文件是运行时使用的规范最新版本：
  - `read/templates/memories/read_path.md`
  - `write/templates/memories/stage_one_system.md`
  - `write/templates/memories/stage_one_input.md`
  - `write/templates/memories/consolidation.md`
- 在 `codex` 中，请直接原地编辑这些无日期模板文件。
- 带日期的快照复制工作流用于单独的 `openai/project/agent_memory/write` harness 仓库，而不是这里。

## 何时运行

流水线在根会话启动时触发，且仅当：

- 会话不是临时会话
- 记忆特性已启用
- 会话不是子 agent 会话
- 状态数据库可用

它在后台异步运行，并按顺序执行两个阶段：阶段 1，然后阶段 2。

## 阶段 1：Rollout 抽取（逐线程）

阶段 1 查找最近符合条件的 rollout，并从每个 rollout 中抽取结构化记忆。

符合条件的 rollout 使用启动认领规则从状态数据库中选择。实际意味着流水线只考虑满足以下条件的 rollout：

- 来自允许的交互式会话来源
- 在配置的时间窗口内
- 空闲时间足够长（避免总结仍在活跃/新鲜的 rollout）
- 尚未被另一个进行中的阶段 1 worker 拥有
- 在启动扫描/认领限制内（每次启动的有界工作量）

执行内容：

- 从状态数据库认领有界的一组 rollout 任务（启动认领）
- 将 rollout 内容过滤为与记忆相关的响应条目
- 将每个 rollout 发送给模型（并行，有并发上限）
- 期望结构化输出包含：
  - 详细的 `raw_memory`
  - 紧凑的 `rollout_summary`
  - 可选的 `rollout_slug`
- 对生成的记忆字段中的机密信息脱敏
- 将成功输出作为阶段 1 输出写回状态数据库

并发 / 协调：

- 阶段 1 并行运行多个抽取任务（有固定并发上限），以便启动时的记忆生成可以同时处理多个 rollout。
- 每个任务在处理前都会在状态数据库中租赁/认领，以防止并发 worker/启动之间的重复工作。
- 失败任务会标记重试退避，以便稍后重试而不是热循环。

任务结果：

- `succeeded`（已生成记忆）
- `succeeded_no_output`（运行有效但未生成有用内容）
- `failed`（在数据库中处理重试退避/租赁）

阶段 1 是将单个 rollout 转换为数据库支持的记忆记录的阶段。

## 阶段 2：全局整合

阶段 2 将最新的阶段 1 输出整合为文件系统记忆产物，然后运行专用的整合 agent。

执行内容：

- 在触碰 memories 根目录之前认领单一全局阶段 2 锁（确保同一时间只有一个整合过程检查或修改工作区）
- 使用阶段 2 选择规则从状态数据库加载有界的一组阶段 1 输出：
  - 忽略 `last_usage` 超出配置的 `max_unused_days` 窗口的记忆
  - 对于没有 `last_usage` 的记忆，回退到 `generated_at`，以便新鲜但从未使用的记忆仍可被选中
  - 优先按 `usage_count`、然后按最近的 `last_usage` / `generated_at` 对符合条件的记忆排序
- 从认领的水位 + 最新输入时间戳计算完成水位
- 同步 memories 根目录下的本地记忆产物：
  - `raw_memories.md`（合并的原始记忆，稳定的线程 ID 升序）
  - `rollout_summaries/`（每个选中的 rollout 一个摘要文件）
- 保持 memories 根目录本身作为 git 基线目录，由 `codex-git-utils` 在 `~/.codex/memories/.git` 下初始化
- 清理不再被选中的陈旧 rollout 摘要
- 清理早于扩展保留窗口的记忆扩展资源文件，使清理出现在工作区 diff 中
- 在 memories 根目录写入 `phase2_workspace_diff.md`，包含从上一次成功阶段 2 基线到当前工作树的 git 风格 diff
- 如果产物同步/清理后记忆工作区没有变化，则标记任务成功并退出

如果记忆工作区有变化，则随后：

- 启动一个内部整合子 agent
- 构建阶段 2 提示词，包含生成的 workspace diff 路径
- 让 agent 参考 `phase2_workspace_diff.md` 获取详细 diff 上下文
- 在无审批、无网络、仅本地写入权限下运行它
- 为该 agent 禁用协作（防止递归委派）
- 在运行期间监视 agent 状态并为全局任务租赁发送心跳
- agent 成功完成后重置记忆 git 基线；在重置前移除生成的 diff 文件，以免删除的内容保留在提示词产物或不可达的 git 对象中
- agent 完成时在状态数据库中标记阶段 2 任务成功/失败

选择与工作区 diff 行为：

- 成功的阶段 2 运行会将其消费的确切阶段 1 快照标记为 `selected_for_phase2 = 1`，并持久化匹配的 `selected_for_phase2_source_updated_at`
- 阶段 1 upsert 会保留之前的 `selected_for_phase2` 基线，直到下一次成功的阶段 2 运行重写它
- 阶段 2 只加载当前 top-N 选中的阶段 1 输入，将 `rollout_summaries/` 直接同步到该选择，按稳定的线程 ID 升序渲染 `raw_memories.md` 以避免用量排名抖动，然后让 git 风格工作区 diff 呈现相对于上一次成功记忆基线的增加、修改和删除
- 当选中输入集为空时，移除陈旧的 `rollout_summaries/` 文件，并将 `raw_memories.md` 重写为空输入占位符；`MEMORY.md`、`memory_summary.md` 和 `skills/` 等整合输出留给 agent 更新

水位行为：

- 全局阶段 2 锁不使用数据库水位作为脏检查；git 工作区脏状态决定是否需要运行 agent。
- 全局阶段 2 任务行仍会记录输入水位，作为任务认领时已知的最新数据库输入时间戳的簿记。
- 阶段 2 使用以下最大值重新计算 `new_watermark`：
  - 认领的水位
  - 实际加载的阶段 1 输入中最新的 `source_updated_at` 时间戳
- 成功后，阶段 2 将该完成水位存入数据库。
- 这避免了记录的完成水位倒退，但并不决定阶段 2 是否有工作。

实际上，该阶段负责刷新磁盘上的记忆工作区，并生成/更新更高层的整合记忆输出。

## 为什么分为两个阶段

- 阶段 1 可扩展到许多 rollout，并生成规范化的逐 rollout 记忆记录。
- 阶段 2 串行化全局整合，使共享记忆产物能够安全、一致地更新。
