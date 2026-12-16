# Codex SDK

将 Codex agent 嵌入你的工作流和应用。

TypeScript SDK 封装 `@openai/codex` 的 `codex` CLI。它启动该 CLI，并通过 stdin/stdout 交换 JSONL 事件。

## 安装

```bash
npm install @openai/codex-sdk
```

需要 Node.js 18+。

## 快速开始

```typescript
import { Codex } from "@openai/codex-sdk";

const codex = new Codex();
const thread = codex.startThread();
const turn = await thread.run("Diagnose the test failure and propose a fix");

console.log(turn.finalResponse);
console.log(turn.items);
```

在同一个 `Thread` 实例上反复调用 `run()` 可继续该对话。

```typescript
const nextTurn = await thread.run("Implement the fix");
```

### 流式响应

`run()` 会缓冲事件直到轮次结束。若要对中间进度（工具调用、流式响应和文件变更通知）做出反应，请改用 `runStreamed()`，它返回结构化事件的异步生成器。

```typescript
const { events } = await thread.runStreamed("Diagnose the test failure and propose a fix");

for await (const event of events) {
  switch (event.type) {
    case "item.completed":
      console.log("item", event.item);
      break;
    case "turn.completed":
      console.log("usage", event.usage);
      break;
  }
}
```

### 结构化输出

Codex agent 可以生成符合指定 schema 的 JSON 响应。schema 可以作为普通 JSON 对象为每个轮次提供。

```typescript
const schema = {
  type: "object",
  properties: {
    summary: { type: "string" },
    status: { type: "string", enum: ["ok", "action_required"] },
  },
  required: ["summary", "status"],
  additionalProperties: false,
} as const;

const turn = await thread.run("Summarize repository status", { outputSchema: schema });
console.log(turn.finalResponse);
```

也可以使用 [`zod-to-json-schema`](https://www.npmjs.com/package/zod-to-json-schema) 包从 [Zod schema](https://github.com/colinhacks/zod) 创建 JSON schema，并将 `target` 设为 `"openAi"`。

```typescript
const schema = z.object({
  summary: z.string(),
  status: z.enum(["ok", "action_required"]),
});

const turn = await thread.run("Summarize repository status", {
  outputSchema: zodToJsonSchema(schema, { target: "openAi" }),
});
console.log(turn.finalResponse);
```

### 附加图片

当需要在文本之外包含图片时，提供结构化输入条目。文本条目会拼接进最终提示词，而图片条目会通过 `--image` 传给 Codex CLI。

```typescript
const turn = await thread.run([
  { type: "text", text: "Describe these screenshots" },
  { type: "local_image", path: "./ui.png" },
  { type: "local_image", path: "./diagram.jpg" },
]);
```

### 恢复现有线程

线程持久化在 `~/.codex/sessions` 中。如果丢失了内存中的 `Thread` 对象，可用 `resumeThread()` 重建它并继续。

```typescript
const savedThreadId = process.env.CODEX_THREAD_ID!;
const thread = codex.resumeThread(savedThreadId);
await thread.run("Implement the fix");
```

### 工作目录控制

Codex 默认在当前工作目录运行。为避免不可恢复的错误，Codex 要求工作目录是 Git 仓库。创建线程时可传入 `skipGitRepoCheck` 选项跳过 Git 仓库检查。

```typescript
const thread = codex.startThread({
  workingDirectory: "/path/to/project",
  skipGitRepoCheck: true,
});
```

### 控制 Codex CLI 环境

默认情况下，Codex CLI 继承 Node.js 进程环境。实例化 `Codex` 客户端时可提供可选的 `env` 参数，完全控制 CLI 接收哪些变量——这对 Electron 应用等沙箱化宿主很有用。

```typescript
const codex = new Codex({
  env: {
    PATH: "/usr/local/bin",
  },
});
```

SDK 仍会在你提供的环境之上注入其所需变量（例如 `CODEX_API_KEY`）。如果设置了 `baseUrl`，SDK 会将其作为 `--config openai_base_url=...` 覆盖传入。

### 传入 `--config` 覆盖

使用 `config` 选项提供额外的 Codex CLI 配置覆盖。SDK 接受 JSON 对象，将其展平为点分路径，并将值序列化为 TOML 字面量，然后作为重复的 `--config key=value` 标志传入。

```typescript
const codex = new Codex({
  config: {
    show_raw_agent_reasoning: true,
    sandbox_workspace_write: { network_access: true },
  },
});
```

对于无法用点分路径表达的配置键，请使用 `configOverrides` 传入原始 TOML 覆盖。每个条目都会原样作为单独的 `--config` 参数转发，不修改 `CODEX_HOME`：

```typescript
const codex = new Codex({
  config: { default_permissions: "audit" },
  configOverrides: ['permissions.audit.filesystem={":root"="read","/path/to/project/.env"="deny"}'],
});
```

原始覆盖在结构化 `config` 覆盖之后应用，并优先于它们。SDK 管理的设置（如 `baseUrl`）和线程特定选项随后应用并优先。
