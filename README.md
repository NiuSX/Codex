<p align="center"><strong>Codex CLI</strong> 是 OpenAI 推出的编程智能体，可在你的本地计算机上运行。
<p align="center">
  <img src="https://github.com/openai/codex/blob/main/.github/codex-cli-splash.png" alt="Codex CLI splash" width="80%" />
</p>
</br>
如果你想在代码编辑器（VS Code、Cursor、Windsurf）中使用 Codex，<a href="https://developers.openai.com/codex/ide">请在 IDE 中安装。</a>
</br>如果你想体验桌面应用，请运行 <code>codex app</code> 或访问 <a href="https://chatgpt.com/codex?app-landing-page=true">Codex App 页面</a>。
</br>如果你在寻找 OpenAI 的<em>云端智能体</em> <strong>Codex Web</strong>，请前往 <a href="https://chatgpt.com/codex">chatgpt.com/codex</a>。</p>

---
## 修改记录文档

[AI修改文档](./README2.md)


## 快速开始

### 安装并运行 Codex CLI

在 Mac 或 Linux 上运行以下命令安装 Codex CLI：

```shell
curl -fsSL https://chatgpt.com/codex/install.sh | sh
```

在 Windows 上运行以下命令安装 Codex CLI：

```shell
powershell -ExecutionPolicy ByPass -c "irm https://chatgpt.com/codex/install.ps1 | iex"
```

独立安装脚本默认从 `https://releases.openai.com/codex` 下载，当元数据或资源下载不可用时回退到 GitHub Releases。若想强制使用 GitHub Releases，请将 `CODEX_INSTALLER_USE_RELEASES_OPENAI_COM` 设为 `false`（也接受 `0` 和 `no`）：

```shell
curl -fsSL https://chatgpt.com/codex/install.sh | CODEX_INSTALLER_USE_RELEASES_OPENAI_COM=false sh
```

```powershell
$env:CODEX_INSTALLER_USE_RELEASES_OPENAI_COM='false'; irm https://chatgpt.com/codex/install.ps1 | iex
```

Codex CLI 也可以通过以下包管理器安装：

```shell
# 使用 npm 安装
npm install -g @openai/codex
```

```shell
# 使用 Homebrew 安装
brew install --cask codex
```

然后只需运行 `codex` 即可开始使用。

<details>
<summary>你也可以前往 <a href="https://github.com/openai/codex/releases/latest">最新的 GitHub Release</a> 下载适合你平台的二进制文件。</summary>

每个 GitHub Release 都包含多个可执行文件，但实际使用时你通常需要以下之一：

- macOS
  - Apple Silicon/arm64：`codex-aarch64-apple-darwin.tar.gz`
  - x86_64（较旧的 Mac 硬件）：`codex-x86_64-apple-darwin.tar.gz`
- Linux
  - x86_64：`codex-x86_64-unknown-linux-musl.tar.gz`
  - arm64：`codex-aarch64-unknown-linux-musl.tar.gz`

每个压缩包里都有一个文件名中包含平台信息的条目（例如 `codex-x86_64-unknown-linux-musl`），因此解压后你大概会想把它重命名为 `codex`。

</details>

### 使用 ChatGPT 套餐配合 Codex

运行 `codex` 并选择 **Sign in with ChatGPT**。我们推荐登录 ChatGPT 账号，以便在你的 Plus、Pro、Business、Edu 或 Enterprise 套餐中使用 Codex。[了解 ChatGPT 套餐包含哪些内容](https://help.openai.com/en/articles/11369540-codex-in-chatgpt)。

你也可以使用 API 密钥配合 Codex，但这需要[额外配置](https://developers.openai.com/codex/auth#sign-in-with-an-api-key)。

## 文档

- [**Codex 文档**](https://developers.openai.com/codex)
- [**参与贡献**](./docs/contributing.md)
- [**安装与构建**](./docs/install.md)
- [**开源基金**](./docs/open-source-fund.md)

本仓库基于 [Apache-2.0 许可证](LICENSE) 授权。
