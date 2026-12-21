use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

mod llm;
mod inventory;
mod ledger;
mod move_ops;
mod plan;
mod review;

const APP_NAME: &str = "tidyread";
const CONFIG_FILE: &str = "config.yaml";

fn main() -> ExitCode {
    match run(env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{APP_NAME}: {error}");
            ExitCode::from(error.code())
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ErrorKind {
    Usage,
    Config,
    Gate,
}

#[derive(Debug)]
struct AppError {
    kind: ErrorKind,
    message: String,
}

impl AppError {
    fn usage(message: impl Into<String>) -> Self {
        Self { kind: ErrorKind::Usage, message: message.into() }
    }

    fn config(message: impl Into<String>) -> Self {
        Self { kind: ErrorKind::Config, message: message.into() }
    }

    fn gate(message: impl Into<String>) -> Self {
        Self { kind: ErrorKind::Gate, message: message.into() }
    }

    fn code(&self) -> u8 {
        match self.kind {
            ErrorKind::Usage | ErrorKind::Config => 5,
            ErrorKind::Gate => 3,
        }
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

fn run(args: Vec<String>) -> Result<(), AppError> {
    let Some(command) = args.first().map(String::as_str) else {
        print_help();
        return Ok(());
    };

    let options = Options::parse(&args[1..])?;
    match command {
        "help" | "--help" | "-h" => {
            print_help();
            Ok(())
        }
        "init" => init(&options),
        "doctor" => doctor(&options),
        "probe" => probe_model(&options),
        "models" => list_models(),
        "summarize" => summarize_file(&options),
        "plan" => create_plan(&options),
        "preview" => preview_plan(&options),
        "trial" => trial_plan(&options),
        "apply" => apply_plan(&options),
        "status" => status(&options),
        "run" => run_pipeline(&options),
        "start" => {
            let mut options = options;
            options.unattended = true;
            run_pipeline(&options)
        }
        "review" => review(&options),
        "undo" => undo(&options),
        "scan" => scan(&options),
        _ => Err(AppError::usage(format!("未知命令 `{command}`，运行 `tidyread help` 查看用法"))),
    }
}

#[derive(Debug, Default)]
struct Options {
    workspace: Option<PathBuf>,
    root: Option<PathBuf>,
    file: Option<PathBuf>,
    plan_sha: Option<String>,
    review_index: Option<usize>,
    review_result: Option<String>,
    finalize_review: bool,
    selected_provider: Option<String>,
    selected_model: Option<String>,
    selected_base_url: Option<String>,
    selected_api_key_env: Option<String>,
    stop_at: Option<String>,
    run_id: Option<String>,
    force: bool,
    unattended: bool,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self, AppError> {
        let mut options = Self::default();
        let mut index = 0;
        while index < args.len() {
            let argument = &args[index];
            let (name, value) = argument.split_once('=').map_or((argument.as_str(), None), |(n, v)| (n, Some(v)));
            match name {
                "--force" => options.force = true,
                "--unattended" => options.unattended = true,
                "--finalize" => options.finalize_review = true,
                "--workspace" | "--root" | "--file" | "--plan-sha" | "--stop-at" | "--run" | "--index" | "--result" | "--provider" | "--model" | "--base-url" | "--api-key-env" => {
                    let value = match value {
                        Some(value) if !value.is_empty() => value.to_owned(),
                        _ => {
                            index += 1;
                            args.get(index).cloned().ok_or_else(|| AppError::usage(format!("{name} 需要一个值")))?
                        }
                    };
                    match name {
                        "--workspace" => options.workspace = Some(expand_path(&value)),
                        "--root" => options.root = Some(expand_path(&value)),
                        "--file" => options.file = Some(expand_path(&value)),
                        "--plan-sha" => options.plan_sha = Some(value),
                        "--index" => options.review_index = Some(value.parse().map_err(|_| AppError::usage("--index 必须是正整数"))?),
                        "--result" => options.review_result = Some(value),
                        "--provider" => options.selected_provider = Some(value),
                        "--model" => options.selected_model = Some(value),
                        "--base-url" => options.selected_base_url = Some(value),
                        "--api-key-env" => options.selected_api_key_env = Some(value),
                        "--stop-at" => options.stop_at = Some(value),
                        "--run" => options.run_id = Some(value),
                        _ => unreachable!(),
                    }
                }
                option if option.starts_with('-') => return Err(AppError::usage(format!("未知选项 `{option}`"))),
                positional => return Err(AppError::usage(format!("不支持位置参数 `{positional}`，请使用带名称的选项"))),
            }
            index += 1;
        }
        Ok(options)
    }
}

fn workspace(options: &Options) -> PathBuf {
    options.workspace.clone().unwrap_or_else(default_workspace)
}

fn default_workspace() -> PathBuf {
    expand_path("~/tidyread-work")
}

fn expand_path(value: &str) -> PathBuf {
    if value == "~" {
        return home_dir();
    }
    if let Some(rest) = value.strip_prefix("~/") {
        return home_dir().join(rest);
    }
    PathBuf::from(value)
}

fn home_dir() -> PathBuf {
    env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

fn init(options: &Options) -> Result<(), AppError> {
    let workspace = workspace(options);
    fs::create_dir_all(&workspace).map_err(|error| AppError::config(format!("无法创建工作区 {}: {error}", workspace.display())))?;
    let config_path = workspace.join(CONFIG_FILE);
    if config_path.exists() && !options.force {
        return Err(AppError::config(format!("配置已存在 {}，如需重建请加 --force", config_path.display())));
    }
    fs::create_dir_all(workspace.join("evidence"))
        .and_then(|_| fs::create_dir_all(workspace.join("review")))
        .and_then(|_| fs::create_dir_all(workspace.join("reports")))
        .and_then(|_| fs::create_dir_all(workspace.join("backups")))
        .map_err(|error| AppError::config(format!("无法创建工作区目录: {error}")))?;
    let config = configured_template(options)?;
    fs::write(&config_path, config)
        .map_err(|error| AppError::config(format!("无法写入 {}: {error}", config_path.display())))?;
    println!("已创建 {}", config_path.display());
    println!("下一步请编辑 model.base_url、model.model 和环境变量名，然后运行 `tidyread doctor --workspace {}`", workspace.display());
    Ok(())
}

fn doctor(options: &Options) -> Result<(), AppError> {
    let workspace = workspace(options);
    let config_path = workspace.join(CONFIG_FILE);
    let config = read_config(&workspace)?;
    let platform = env::consts::OS;
    if platform != "macos" {
        return Err(AppError::gate(format!("首期只支持 macOS，当前平台为 {platform}")));
    }
    let model_config = llm::ModelConfig::from_config(&config).map_err(|error| AppError::config(error.to_string()))?;
    let api_key_env = model_config.api_key_env.as_str();
    let model = model_config.model.as_str();
    let has_key = !api_key_env.is_empty() && env::var_os(api_key_env).is_some();
    println!("平台       macOS");
    println!("工作区     {}", workspace.display());
    println!("配置       {}", config_path.display());
    println!("供应商     {}", model_config.provider);
    println!("模型       {}", if model.is_empty() { "未配置" } else { model });
    println!("密钥环境变量 {}", if model_config.provider == "ollama" { "本地模型无需密钥" } else if has_key { "已设置" } else { "未设置" });
    if model.is_empty() || (model_config.provider != "ollama" && api_key_env.is_empty()) {
        return Err(AppError::config("模型配置不完整，请填写 model.model 和兼容接口的 model.api_key_env"));
    }
    Ok(())
}

fn probe_model(options: &Options) -> Result<(), AppError> {
    let workspace = workspace(options);
    let config = read_config(&workspace)?;
    let model_config = llm::ModelConfig::from_config(&config).map_err(|error| AppError::config(error.to_string()))?;
    let result = llm::probe(&model_config).map_err(|error| AppError::gate(error.to_string()))?;
    if result.actual_model != result.configured_model {
        return Err(AppError::gate(format!("实际模型 {} 与配置模型 {} 不一致", result.actual_model, result.configured_model)));
    }
    println!("模型连通成功");
    println!("实际模型 {}", result.actual_model);
    Ok(())
}

fn list_models() -> Result<(), AppError> {
    println!("可选模型");
    println!("  Codex/GPT（默认）  provider=openai_compat  model=gpt-5.2-codex");
    println!("  OpenAI 兼容自定义  provider=openai_compat  model=<你的模型名>");
    println!("  本地 Ollama         provider=ollama          model=<本地模型名>");
    println!("  Claude/Anthropic    已禁用");
    println!();
    println!("初始化时可用 --provider、--model、--base-url、--api-key-env 选择模型");
    Ok(())
}

fn summarize_file(options: &Options) -> Result<(), AppError> {
    let workspace = workspace(options);
    let path = options.file.clone().ok_or_else(|| AppError::usage("summarize 需要 --file PATH"))?;
    let content = fs::read_to_string(&path).map_err(|error| AppError::config(format!("无法读取 {}: {error}", path.display())))?;
    let config = read_config(&workspace)?;
    let model_config = llm::ModelConfig::from_config(&config).map_err(|error| AppError::config(error.to_string()))?;
    let schema = serde_json::json!({"type": "object"});
    let completion = llm::complete(&model_config, "summarize", &content, &schema).map_err(|error| AppError::gate(error.to_string()))?;
    println!("任务 {}", completion.task);
    println!("实际模型 {}", completion.actual_model);
    println!("{}", completion.content);
    Ok(())
}

fn create_plan(options: &Options) -> Result<(), AppError> {
    let workspace = workspace(options);
    let file = options.file.clone().ok_or_else(|| AppError::usage("plan 需要 --file PATH"))?;
    let config = read_config(&workspace)?;
    let (path, sha, item) = plan::create_for_file(&config, &file, &workspace).map_err(AppError::gate)?;
    println!("方案 {}", path.display());
    println!("方案 SHA {sha}");
    println!("动作 {}", item.action);
    println!("目标 {}", item.target.as_ref().map(|target| target.display().to_string()).unwrap_or_else(|| "原地保留".into()));
    println!("理由 {}", item.reason);
    Ok(())
}

fn verified_plan(options: &Options) -> Result<(Vec<plan::PlanItem>, String), AppError> {
    let sha = options.plan_sha.clone().ok_or_else(|| AppError::usage("该命令需要 --plan-sha SHA"))?;
    let workspace = workspace(options);
    let items = plan::read_and_verify(&workspace, &sha).map_err(AppError::gate)?;
    let config = read_config(&workspace)?;
    plan::validate_items(&config, &items).map_err(AppError::gate)?;
    Ok((items, sha))
}

fn preview_plan(options: &Options) -> Result<(), AppError> {
    let (items, sha) = verified_plan(options)?;
    println!("方案 SHA {sha}");
    for item in &items {
        println!("{}\t{}\t{}\t{}", item.action, item.source.display(), item.target.as_ref().map(|target| target.display().to_string()).unwrap_or_default(), item.reason);
    }
    Ok(())
}

fn trial_plan(options: &Options) -> Result<(), AppError> {
    let (items, sha) = verified_plan(options)?;
    let count = move_ops::trial(&items).map_err(AppError::gate)?;
    println!("方案 SHA {sha}");
    println!("试搬并精确撤回 {count} 项");
    Ok(())
}

fn apply_plan(options: &Options) -> Result<(), AppError> {
    let (items, sha) = verified_plan(options)?;
    let run_id = format!("run-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());
    let count = move_ops::apply(&items, &workspace(options), &run_id).map_err(AppError::gate)?;
    println!("方案 SHA {sha}");
    println!("运行 ID {run_id}");
    println!("已搬放 {count} 项");
    Ok(())
}

fn status(options: &Options) -> Result<(), AppError> {
    let workspace = workspace(options);
    let config = workspace.join(CONFIG_FILE);
    let state_db = workspace.join("state.db");
    println!("工作区 {}", workspace.display());
    println!("配置 {}", if config.exists() { "已创建" } else { "未创建" });
    if state_db.exists() {
        let ledger = ledger::Ledger::open(&workspace).map_err(|error| AppError::config(format!("无法读取状态账: {error}")))?;
        println!("状态账 已创建，文件记录 {} 项", ledger.file_count().map_err(|error| AppError::config(format!("无法统计状态账: {error}")))?);
    } else {
        println!("状态账 未创建");
    }
    println!("当前实现阶段 扫描、模型建议和显式方案搬放");
    Ok(())
}

fn scan(options: &Options) -> Result<(), AppError> {
    let workspace = workspace(options);
    let root = options.root.clone().ok_or_else(|| AppError::usage("scan 需要 --root PATH"))?;
    if !root.is_dir() {
        return Err(AppError::config(format!("扫描根目录不存在或不是目录: {}", root.display())));
    }
    fs::create_dir_all(workspace.join("evidence")).map_err(|error| AppError::config(format!("无法创建证据目录: {error}")))?;
    let ledger = ledger::Ledger::open(&workspace).map_err(|error| AppError::config(format!("无法打开状态账: {error}")))?;
    let output = workspace.join("evidence").join("scan.tsv");
    let mut file = fs::File::create(&output).map_err(|error| AppError::config(format!("无法写入扫描证据: {error}")))?;
    use std::io::Write;
    writeln!(file, "path\ttype\tsize\tsha256\tstate").map_err(|error| AppError::config(error.to_string()))?;
    let scanned_at = format!("{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());
    let summary = inventory::scan(&root, &workspace, &ledger, &mut file, &scanned_at).map_err(|error| AppError::config(format!("扫描失败: {error}")))?;
    println!("已扫描 {} 项", summary.count);
    println!("证据 {}", summary.output.display());
    println!("状态账 {}", workspace.join("state.db").display());
    Ok(())
}

fn run_pipeline(options: &Options) -> Result<(), AppError> {
    let workspace = workspace(options);
    let _root = options.root.clone().ok_or_else(|| AppError::usage("run 需要 --root PATH"))?;
    let config = read_config(&workspace)?;
    if !options.unattended && yaml_value(&config, "unattended") != Some("true") {
        return Err(AppError::gate("配置未开启 unattended: true，文件不会被修改"));
    }
    scan(options)?;
    let candidates = fs::read_to_string(workspace.join("evidence/scan.tsv"))
        .map_err(|error| AppError::config(format!("无法读取扫描证据: {error}")))?
        .lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.splitn(5, '\t').collect();
            if fields.len() == 5 && fields[4] == "included" { Some(PathBuf::from(fields[0])) } else { None }
        })
        .collect::<Vec<_>>();
    let (plan_path, plan_sha, items) = plan::create_for_files(&config, &candidates, &workspace).map_err(AppError::gate)?;
    plan::validate_items(&config, &items).map_err(AppError::gate)?;
    println!("方案 {}", plan_path.display());
    println!("方案 SHA {plan_sha}");
    if options.stop_at.as_deref() == Some("preview") {
        for item in &items { println!("{}\t{}\t{}", item.action, item.source.display(), item.target.as_ref().map(|target| target.display().to_string()).unwrap_or_default()); }
        return Ok(());
    }
    let trial_count = move_ops::trial(&items).map_err(AppError::gate)?;
    let run_id = format!("run-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());
    let moved_count = move_ops::apply(&items, &workspace, &run_id).map_err(AppError::gate)?;
    let needs_human = items.iter().filter(|item| item.action == "needs_human").count();
    let review_page = review::write_page(&workspace, &items).map_err(AppError::config)?;
    let report = workspace.join("reports/report.md");
    fs::write(&report, format!("# tidyread 报告\n\n状态\n\n部分完成：待人工抽查\n\n- 方案 SHA {plan_sha}\n- 试搬并撤回 {trial_count} 项\n- 已搬放 {moved_count} 项\n- 待人工判断 {needs_human} 项\n- 抽查页 {}\n- 撤回命令 `tidyread undo --workspace {} --run {run_id}`\n", review_page.display(), workspace.display()))
        .map_err(|error| AppError::config(format!("无法写入报告: {error}")))?;
    println!("运行 ID {run_id}");
    println!("报告 {}", report.display());
    Ok(())
}

fn review(options: &Options) -> Result<(), AppError> {
    let workspace = workspace(options);
    if !workspace.join("review").is_dir() {
        return Err(AppError::config(format!("抽查目录不存在: {}", workspace.join("review").display())));
    }
    if let (Some(index), Some(result)) = (options.review_index, options.review_result.as_deref()) {
        review::record(&workspace, index, result).map_err(AppError::gate)?;
        println!("已记录第 {index} 项抽查结果 {result}");
    } else if options.review_index.is_some() || options.review_result.is_some() {
        return Err(AppError::usage("记录抽查需要同时提供 --index N 和 --result support|reject|unclear"));
    }
    let plan_sha = fs::read_to_string(workspace.join("reports/plan.sha256"))
        .map_err(|error| AppError::config(format!("无法读取方案 SHA: {error}")))?;
    let items = plan::read_and_verify(&workspace, plan_sha.trim()).map_err(AppError::gate)?;
    let page = review::write_page(&workspace, &items).map_err(AppError::config)?;
    println!("抽查页 {}", page.display());
    if options.finalize_review {
        let (support, reject, unclear) = review::finalize(&workspace, items.len()).map_err(AppError::gate)?;
        println!("抽查完成，支持 {support}，不支持 {reject}，无法判断 {unclear}");
    }
    Ok(())
}

fn undo(options: &Options) -> Result<(), AppError> {
    let run_id = options.run_id.as_deref().ok_or_else(|| AppError::usage("undo 需要 --run RUN_ID"))?;
    let count = move_ops::undo(&workspace(options), run_id).map_err(AppError::gate)?;
    println!("运行 ID {run_id}");
    println!("已撤回 {count} 项");
    Ok(())
}

fn read_config(workspace: &Path) -> Result<String, AppError> {
    let path = workspace.join(CONFIG_FILE);
    fs::read_to_string(&path).map_err(|error| AppError::config(format!("无法读取 {}: {error}，请先运行 `tidyread init`", path.display())))
}

fn yaml_value<'a>(config: &'a str, key: &str) -> Option<&'a str> {
    config.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.trim() == key {
            let value = value.trim().trim_matches('"').trim_matches('\'');
            (!value.is_empty()).then_some(value)
        } else {
            None
        }
    })
}

fn config_template() -> &'static str {
    r#"version: 1
workspace: ~/tidyread-work

scan:
  roots: [~/Desktop, ~/Documents]
  follow_symlinks: false

protect:
  whole_tree: [~/Library, /Applications, ~/Developer]
  auto_detect:
    git_repos: true
    python_envs: true
    app_bundles: true
    cloud_sync_dirs: true
    hidden_dirs: true
    referenced_by_code: true
    link_targets: true
  current_paths: []

categories:
  root: ~/资料库
  max_subfolders_per_level: 12
  items: []

model:
  provider: openai_compat
  base_url: https://api.openai.com/v1
  model: gpt-5.2-codex
  api_key_env: OPENAI_API_KEY
  vision: false
  max_input_chars: 6000
  max_concurrency: 4
  timeout_s: 120
  trusted_for_sensitive: false

budget:
  max_tokens: null
  max_hours: null
  on_exhausted: wait

acceptance:
  seed: auto
  sample_size: 60
  pass_line: 57
  reviewer: human

apply:
  unattended: false
  trial_size: 5
  batch_size: 100
  on_target_exists: refuse

privacy:
  redact_patterns: [phone, id_card, bank_card, email, api_key]
  sensitive_categories: [合同, 证照, 财务, 客户信息]
"#
}

fn configured_template(options: &Options) -> Result<String, AppError> {
    let provider = options.selected_provider.as_deref().unwrap_or("openai_compat");
    let model = options.selected_model.as_deref().unwrap_or("gpt-5.2-codex");
    let model_lower = model.to_ascii_lowercase();
    if provider == "anthropic" || model_lower.contains("claude") || model_lower.contains("anthropic") {
        return Err(AppError::config("Claude/Anthropic 模型已禁用，请选择 Codex/GPT 或 Ollama 模型"));
    }
    if !matches!(provider, "openai_compat" | "ollama") {
        return Err(AppError::config("可选供应商只有 openai_compat 和 ollama"));
    }
    let base_url = options.selected_base_url.as_deref().unwrap_or(if provider == "ollama" { "http://127.0.0.1:11434" } else { "https://api.openai.com/v1" });
    let api_key_env = options.selected_api_key_env.as_deref().unwrap_or(if provider == "ollama" { "" } else { "OPENAI_API_KEY" });
    Ok(config_template()
        .replace("provider: openai_compat", &format!("provider: {provider}"))
        .replace("base_url: https://api.openai.com/v1", &format!("base_url: {base_url}"))
        .replace("model: gpt-5.2-codex", &format!("model: {model}"))
        .replace("api_key_env: OPENAI_API_KEY", &format!("api_key_env: {api_key_env}")))
}

fn print_help() {
    println!("{APP_NAME} 资料精读与可撤回整理");
    println!();
    println!("用法");
    println!("  tidyread init [--workspace PATH] [--provider NAME] [--model NAME] [--base-url URL] [--api-key-env NAME] [--force]");
    println!("  tidyread doctor [--workspace PATH]");
    println!("  tidyread probe [--workspace PATH]");
    println!("  tidyread models");
    println!("  tidyread summarize --file PATH [--workspace PATH]");
    println!("  tidyread plan --file PATH [--workspace PATH]");
    println!("  tidyread preview --plan-sha SHA [--workspace PATH]");
    println!("  tidyread trial --plan-sha SHA [--workspace PATH]");
    println!("  tidyread apply --plan-sha SHA [--workspace PATH]");
    println!("  tidyread review [--workspace PATH]");
    println!("  tidyread review --index N --result support|reject|unclear [--workspace PATH]");
    println!("  tidyread review --finalize [--workspace PATH]");
    println!("  tidyread scan --root PATH [--workspace PATH]");
    println!("  tidyread status [--workspace PATH]");
    println!("  tidyread run --root PATH [--workspace PATH] [--stop-at preview]");
    println!("  tidyread start --root PATH [--workspace PATH]");
    println!("  tidyread undo --run RUN_ID [--workspace PATH]");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_workspace_and_root() {
        let args = vec!["--workspace".into(), "~/work".into(), "--root=/tmp/input".into()];
        let options = Options::parse(&args).expect("options should parse");
        assert_eq!(options.workspace, Some(home_dir().join("work")));
        assert_eq!(options.root, Some(PathBuf::from("/tmp/input")));
    }

    #[test]
    fn rejects_unknown_option() {
        let args = vec!["--danger".into()];
        assert!(Options::parse(&args).is_err());
    }

    #[test]
    fn config_template_keeps_unattended_disabled() {
        assert!(config_template().contains("unattended: false"));
        assert!(config_template().contains("model: gpt-5.2-codex"));
        assert!(!config_template().to_ascii_lowercase().contains("claude"));
    }

    #[test]
    fn configured_template_allows_model_selection_and_rejects_claude() {
        let mut options = Options::default();
        options.selected_provider = Some("ollama".into());
        options.selected_model = Some("llama3.2".into());
        assert!(configured_template(&options).expect("ollama config").contains("provider: ollama"));
        options.selected_model = Some("claude-sonnet".into());
        assert!(configured_template(&options).is_err());
    }
}
