use crate::inventory;
use crate::llm;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct PlanItem {
    pub source: PathBuf,
    pub source_sha256: String,
    pub action: String,
    pub target: Option<PathBuf>,
    pub reason: String,
}

pub fn create_for_file(config: &str, file: &Path, workspace: &Path) -> Result<(PathBuf, String, PlanItem), String> {
    let (path, sha, mut items) = create_for_files(config, &[file.to_owned()], workspace)?;
    Ok((path, sha, items.remove(0)))
}

pub fn create_for_files(config: &str, files: &[PathBuf], workspace: &Path) -> Result<(PathBuf, String, Vec<PlanItem>), String> {
    let model_config = llm::ModelConfig::from_config(config).map_err(|error| error.to_string())?;
    let mut items = Vec::with_capacity(files.len());
    for file in files {
        items.push(classify_file(&model_config, config, file)?);
    }
    let plan_path = workspace.join("reports/plan.tsv");
    fs::create_dir_all(workspace.join("reports")).map_err(|error| format!("无法创建方案目录: {error}"))?;
    let mut output = fs::File::create(&plan_path).map_err(|error| format!("无法写入方案: {error}"))?;
    writeln!(output, "source\tsource_sha256\taction\ttarget\treason").map_err(|error| error.to_string())?;
    for item in &items {
        writeln!(output, "{}\t{}\t{}\t{}\t{}", item.source.display(), item.source_sha256, item.action, item.target.as_ref().map(|path| path.display().to_string()).unwrap_or_default(), item.reason.replace(['\t', '\n'], " ")).map_err(|error| error.to_string())?;
    }
    output.flush().map_err(|error| error.to_string())?;
    let plan_sha = sha256_bytes(&fs::read(&plan_path).map_err(|error| error.to_string())?);
    fs::write(workspace.join("reports/plan.sha256"), format!("{plan_sha}\n")).map_err(|error| error.to_string())?;
    Ok((plan_path, plan_sha, items))
}

fn classify_file(model_config: &llm::ModelConfig, config: &str, file: &Path) -> Result<PlanItem, String> {
    let content = match fs::read_to_string(file) {
        Ok(content) => content,
        Err(error) => {
            let source_sha256 = inventory::sha256_file(file).map_err(|hash_error| format!("无法计算原件指纹: {hash_error}"))?;
            return Ok(PlanItem { source: file.to_owned(), source_sha256, action: "needs_human".into(), target: None, reason: format!("当前版本无法抽取此格式，留在原处。{error}") });
        }
    };
    let schema = serde_json::json!({
        "type": "object",
        "properties": {
            "action": {"type": "string", "enum": ["move", "keep", "quarantine", "needs_human"]},
            "target": {"type": "string"},
            "reason": {"type": "string"}
        },
        "required": ["action", "reason"]
    });
    let prompt = format!("请为下面这份资料提出整理建议。action 只能是 move、keep、quarantine、needs_human。target 必须是目标文件的完整路径，建议放在配置的分类根目录中。不要执行任何操作。\n\n文件名：{}\n正文：\n{}", file.display(), content);
    let completion = llm::complete(model_config, "classify", &prompt, &schema).map_err(|error| error.to_string())?;
    normalize_item(file, &completion.content, config)
}

pub fn read_and_verify(workspace: &Path, expected_sha: &str) -> Result<Vec<PlanItem>, String> {
    let path = workspace.join("reports/plan.tsv");
    let bytes = fs::read(&path).map_err(|error| format!("无法读取方案 {}: {error}", path.display()))?;
    let actual = sha256_bytes(&bytes);
    if actual != expected_sha {
        return Err(format!("方案 SHA 不一致，期望 {expected_sha}，实际 {actual}"));
    }
    let text = String::from_utf8(bytes).map_err(|error| format!("方案不是 UTF-8: {error}"))?;
    text.lines().skip(1).filter(|line| !line.trim().is_empty()).map(parse_line).collect()
}

pub fn validate_items(config: &str, items: &[PlanItem]) -> Result<(), String> {
    let category_root = yaml_value(config, "root").map(expand_path).unwrap_or_else(|| PathBuf::from("资料库"));
    let category_root = normalize_path(&category_root);
    for item in items {
        if !matches!(item.action.as_str(), "move" | "keep" | "quarantine" | "needs_human") {
            return Err(format!("方案包含未知动作 {}", item.action));
        }
        match item.action.as_str() {
            "move" => {
                let target = item.target.as_ref().ok_or_else(|| format!("搬放项缺少目标路径: {}", item.source.display()))?;
                let normalized_target = normalize_path(target);
                if !normalized_target.starts_with(&category_root) {
                    return Err(format!("方案目标越出分类根目录: {}", target.display()));
                }
                if normalized_target == normalize_path(&item.source) {
                    return Err(format!("方案目标与原件相同: {}", item.source.display()));
                }
            }
            _ if item.target.is_some() => {
                return Err(format!("非搬放项不允许带目标路径: {}", item.source.display()));
            }
            _ => {}
        }
    }
    Ok(())
}

fn parse_line(line: &str) -> Result<PlanItem, String> {
    let fields: Vec<&str> = line.splitn(5, '\t').collect();
    if fields.len() != 5 { return Err("方案行字段数量不正确".into()); }
    Ok(PlanItem {
        source: PathBuf::from(fields[0]),
        source_sha256: fields[1].to_owned(),
        action: fields[2].to_owned(),
        target: (!fields[3].is_empty()).then(|| PathBuf::from(fields[3])),
        reason: fields[4].to_owned(),
    })
}

fn normalize_item(file: &Path, response: &serde_json::Value, config: &str) -> Result<PlanItem, String> {
    let source_sha256 = inventory::sha256_file(file).map_err(|error| format!("无法计算原件指纹: {error}"))?;
    let raw_action = response.get("action").and_then(serde_json::Value::as_str).unwrap_or("needs_human");
    let reason = response.get("reason").and_then(serde_json::Value::as_str).unwrap_or("模型没有给出理由").to_owned();
    let category_root = yaml_value(config, "root").map(expand_path).unwrap_or_else(|| PathBuf::from("资料库"));
    let raw_target = response.get("target").and_then(serde_json::Value::as_str).filter(|target| !target.is_empty());
    let target = raw_target.map(expand_path);
    let valid_action = matches!(raw_action, "move" | "keep" | "quarantine" | "needs_human");
    let target_inside_root = target.as_ref().is_some_and(|path| path.starts_with(&category_root));
    let can_move = raw_action == "move" && valid_action && target_inside_root && target.is_some() && !inventory::is_protected(file);
    let action = if can_move { "move" } else if valid_action && raw_action != "move" { raw_action } else { "needs_human" };
    let reason = if action == "needs_human" && raw_action == "move" && !target_inside_root { format!("目标不在分类根目录内。{reason}") } else if action == "needs_human" && inventory::is_protected(file) { format!("原件受保护。{reason}") } else { reason };
    Ok(PlanItem { source: file.to_owned(), source_sha256, action: action.to_owned(), target: if action == "move" { target } else { None }, reason })
}

fn yaml_value<'a>(config: &'a str, key: &str) -> Option<&'a str> {
    config.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.trim() == key {
            let value = value.trim().trim_matches('"').trim_matches('\'');
            (!value.is_empty()).then_some(value)
        } else { None }
    })
}

fn expand_path(value: &str) -> PathBuf {
    if let Some(rest) = value.strip_prefix("~/") { std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")).join(rest) } else { PathBuf::from(value) }
}

fn normalize_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::Prefix(prefix) => normalized.push(prefix.as_os_str()),
            std::path::Component::RootDir => normalized.push(std::path::MAIN_SEPARATOR.to_string()),
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            std::path::Component::Normal(value) => normalized.push(value),
        }
    }
    normalized
}

fn sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}
