# tidyread Skill

Skill 负责把用户的请求转换成 `tidyread` CLI 调用，解释阶段报告，展示停机原因，并保留人工抽查入口。

文件操作必须由 Rust CLI 执行。Skill 不直接执行移动、删除或撤回操作，也不修改状态账。

开始前运行 `tidyread doctor` 和 `tidyread probe`。正式整理前先用假资料验证配置和模型适配。

默认模型是 Codex/GPT。可以用 `tidyread models` 查看选项，或在 `init` 时用 `--provider`、`--model`、`--base-url` 和 `--api-key-env` 选择模型。Claude/Anthropic 模型禁止使用。

一键归纳整理调用 `tidyread start --root PATH`。如果使用 `tidyread run --root PATH`，需要先配置 `apply.unattended: true`。运行完成后打开 `review/index.html`，用 `tidyread review --index N --result support|reject|unclear` 记录人工结果，再执行 `tidyread review --finalize`。
