# tidyread

资料精读与可撤回整理工具，交付形态为 Skill 加 Rust CLI。

当前工程处于实现阶段。默认模型是 Codex/GPT，具体模型可在初始化时选择，也可以选择本地 Ollama。Claude/Anthropic 模型已禁用。现已提供可编译 CLI、工作区初始化、macOS 自检、SQLite 扫描账、模型调用、分类方案、试搬、无人值守搬放、人工抽查和撤回。PDF、Office、OCR 以及更完整的保护规则仍在后续实现。

## 从 GitHub Release 安装

macOS 用户使用固定版本安装器。安装器会识别 Apple Silicon 或 Intel 架构，下载对应 GitHub Release 包，校验 SHA-256，再安装到 `~/.local/bin`。

```sh
curl -fsSL https://raw.githubusercontent.com/ningbolulu/tidyread/v0.1.8/install.sh | sh
```

安装器默认使用 `ningbolulu/tidyread` 的固定 `v0.1.8` Release。需要安装其他版本时，先设置 `TIDYREAD_REPO` 和 `TIDYREAD_VERSION`。

把 `~/.local/bin` 加入 `PATH` 后运行：

```sh
tidyread init
tidyread models
tidyread doctor
tidyread probe
tidyread scan --root ~/Desktop
tidyread start --root ~/Desktop
tidyread review
tidyread review --index 1 --result support
tidyread review --finalize
```

配置好模型后，`tidyread start --root PATH` 是一键归纳整理入口，会执行扫描、模型归类、方案生成、试搬、搬放、报告和人工抽查页。模型建议必须返回分类根目录内的目标，目标已存在、原件哈希变化、受保护路径和模型名称不一致都会停止。未能安全判断的文件留在原处。运行完成后打开抽查页，记录结果并执行 `review --finalize`。`tidyread run` 继续遵守配置中的 `apply.unattended: true` 闸门。

初始化时可以选择模型。

```sh
tidyread init --provider openai_compat --model gpt-5.2-codex \\
  --base-url https://api.openai.com/v1 --api-key-env OPENAI_API_KEY
```

`tidyread init --provider ollama --model llama3.2` 可切换到本地 Ollama。Claude/Anthropic 配置会被拒绝。

当前首期支持文本和 Markdown 文件的完整闭环。真实资料接入前请先用假资料验证。

## 开发者构建

需要 Rust 1.99 或兼容版本。

```sh
cargo test
cargo build --release
./target/release/tidyread help
```

## 模型与密钥

配置文件只保存环境变量名，不保存密钥值。密钥必须在当前电脑的环境变量中提供。

实现范围、阶段闸门、输出契约、历史坑和验收标准见工作区中的 `精读整理技能/骨架设计稿-v0.5.md`。发布前必须完成假资料测试，并在两种 macOS 架构的干净环境中验证安装。
