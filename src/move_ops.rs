use crate::inventory;
use crate::plan::PlanItem;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

pub fn trial(items: &[PlanItem]) -> Result<usize, String> {
    let mut moved = Vec::new();
    for item in items.iter().filter(|item| item.action == "move") {
        let target = item.target.as_ref().ok_or_else(|| "搬放项缺少目标路径".to_owned())?;
        validate_item(item, target)?;
        if let Some(parent) = target.parent() { fs::create_dir_all(parent).map_err(|error| format!("无法创建试搬目录: {error}"))?; }
        fs::rename(&item.source, target).map_err(|error| format!("试搬失败 {} → {}: {error}", item.source.display(), target.display()))?;
        moved.push((item.source.clone(), target.clone(), item.source_sha256.clone()));
    }
    for (source, target, expected_hash) in moved.iter().rev() {
        fs::rename(target, source).map_err(|error| format!("试搬撤回失败 {} → {}: {error}", target.display(), source.display()))?;
        let actual = inventory::sha256_file(source).map_err(|error| format!("试搬撤回后无法校验 {}: {error}", source.display()))?;
        if &actual != expected_hash { return Err(format!("试搬撤回指纹不一致: {}", source.display())); }
    }
    Ok(moved.len())
}

pub fn apply(items: &[PlanItem], workspace: &Path, run_id: &str) -> Result<usize, String> {
    let mut moved: Vec<(PlanItem, std::path::PathBuf)> = Vec::new();
    let log_path = workspace.join("evidence/moves.tsv");
    fs::create_dir_all(workspace.join("evidence")).map_err(|error| format!("无法创建搬放证据目录: {error}"))?;
    for item in items.iter().filter(|item| item.action == "move") {
        let target = item.target.as_ref().ok_or_else(|| "搬放项缺少目标路径".to_owned())?;
        if let Err(error) = validate_item(item, target).and_then(|()| {
            if let Some(parent) = target.parent() { fs::create_dir_all(parent).map_err(|error| format!("无法创建目标目录: {error}"))?; }
            fs::rename(&item.source, target).map_err(|error| format!("搬放失败 {} → {}: {error}", item.source.display(), target.display()))?;
            let actual = inventory::sha256_file(target).map_err(|error| format!("搬放后无法校验 {}: {error}", target.display()))?;
            if actual != item.source_sha256 { return Err(format!("搬放后指纹不一致: {}", target.display())); }
            Ok(())
        }) {
            rollback(&moved)?;
            return Err(error);
        }
        moved.push((item.clone(), target.clone()));
    }
    let mut log = OpenOptions::new().create(true).append(true).open(&log_path).map_err(|error| format!("无法写入撤回日志: {error}"))?;
    if log.metadata().map_err(|error| error.to_string())?.len() == 0 { writeln!(log, "run_id\tsource\ttarget\tsha256\tstatus").map_err(|error| error.to_string())?; }
    for (item, target) in &moved { writeln!(log, "{}\t{}\t{}\t{}\tapplied", run_id, item.source.display(), target.display(), item.source_sha256).map_err(|error| error.to_string())?; }
    Ok(moved.len())
}

pub fn undo(workspace: &Path, run_id: &str) -> Result<usize, String> {
    let path = workspace.join("evidence/moves.tsv");
    let text = fs::read_to_string(&path).map_err(|error| format!("无法读取撤回日志: {error}"))?;
    let mut undone = 0;
    let lines: Vec<&str> = text.lines().skip(1).filter(|line| !line.is_empty()).collect();
    for line in lines.into_iter().rev() {
        let fields: Vec<&str> = line.splitn(5, '\t').collect();
        if fields.len() != 5 || fields[0] != run_id || fields[4] != "applied" { continue; }
        let source = std::path::PathBuf::from(fields[1]);
        let target = std::path::PathBuf::from(fields[2]);
        if !target.is_file() { return Err(format!("撤回源不存在: {}", target.display())); }
        let actual = inventory::sha256_file(&target).map_err(|error| format!("撤回前无法校验 {}: {error}", target.display()))?;
        if actual != fields[3] { return Err(format!("撤回拒绝覆盖已变化文件: {}", target.display())); }
        if source.exists() { return Err(format!("撤回目标已存在，拒绝覆盖: {}", source.display())); }
        fs::rename(&target, &source).map_err(|error| format!("撤回失败 {} → {}: {error}", target.display(), source.display()))?;
        undone += 1;
    }
    Ok(undone)
}

fn validate_item(item: &PlanItem, target: &Path) -> Result<(), String> {
    if !item.source.is_file() { return Err(format!("原件不存在: {}", item.source.display())); }
    if inventory::is_protected(&item.source) { return Err(format!("原件受保护，拒绝搬放: {}", item.source.display())); }
    if target.exists() { return Err(format!("目标已存在，拒绝覆盖: {}", target.display())); }
    let actual = inventory::sha256_file(&item.source).map_err(|error| format!("无法读取原件: {error}"))?;
    if actual != item.source_sha256 { return Err(format!("原件指纹已变化: {}", item.source.display())); }
    Ok(())
}

fn rollback(moved: &[(PlanItem, std::path::PathBuf)]) -> Result<(), String> {
    for (item, target) in moved.iter().rev() {
        if target.exists() && !item.source.exists() { fs::rename(target, &item.source).map_err(|error| format!("自动撤回失败: {error}"))?; }
    }
    Ok(())
}
