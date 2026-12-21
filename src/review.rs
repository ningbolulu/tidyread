use crate::plan::PlanItem;
use std::fs;
use std::path::{Path, PathBuf};

pub fn write_page(workspace: &Path, items: &[PlanItem]) -> Result<PathBuf, String> {
    let review_dir = workspace.join("review");
    fs::create_dir_all(&review_dir).map_err(|error| format!("无法创建抽查目录: {error}"))?;
    let page = review_dir.join("index.html");
    let mut output = String::from("<!doctype html><meta charset=\"utf-8\"><title>tidyread 人工抽查</title><h1>tidyread 人工抽查</h1><p>请对每项选择支持、不支持或无法判断。结果记录在 answers.tsv。</p><table border=\"1\"><tr><th>编号</th><th>文件名</th><th>摘要/理由</th><th>建议动作</th><th>人工结果</th></tr>");
    for (index, item) in items.iter().enumerate() {
        let basename = item.source.file_name().and_then(|name| name.to_str()).unwrap_or("未知文件");
        let excerpt = fs::read_to_string(&item.source).ok().map(|text| text.chars().take(600).collect::<String>()).unwrap_or_else(|| "无法读取原文片段".into());
        output.push_str(&format!("<tr><td>{}</td><td>{}</td><td><pre>{}</pre><p>{}</p></td><td>{}</td><td>支持 / 不支持 / 无法判断</td></tr>", index + 1, escape_html(basename), escape_html(&excerpt), escape_html(&item.reason), escape_html(&item.action)));
    }
    output.push_str("</table>");
    fs::write(&page, output).map_err(|error| format!("无法写入抽查页: {error}"))?;
    let answers = review_dir.join("answers.tsv");
    if !answers.exists() { fs::write(&answers, "index\tresult\n").map_err(|error| format!("无法初始化抽查记录: {error}"))?; }
    Ok(page)
}

pub fn record(workspace: &Path, index: usize, result: &str) -> Result<(), String> {
    if index == 0 { return Err("抽查编号从 1 开始".into()); }
    if !matches!(result, "support" | "reject" | "unclear") { return Err("抽查结果只能是 support、reject 或 unclear".into()); }
    let path = workspace.join("review/answers.tsv");
    let text = fs::read_to_string(&path).map_err(|error| format!("无法读取抽查记录: {error}"))?;
    let mut rows: Vec<(usize, String)> = text.lines().skip(1).filter_map(|line| {
        let mut fields = line.splitn(2, '\t');
        Some((fields.next()?.parse().ok()?, fields.next()?.to_owned()))
    }).filter(|(existing, _)| *existing != index).collect();
    rows.push((index, result.to_owned()));
    rows.sort_by_key(|(existing, _)| *existing);
    let mut output = String::from("index\tresult\n");
    for (existing, value) in rows { output.push_str(&format!("{existing}\t{value}\n")); }
    fs::write(path, output).map_err(|error| format!("无法写入抽查记录: {error}"))
}

pub fn finalize(workspace: &Path, item_count: usize) -> Result<(usize, usize, usize), String> {
    let path = workspace.join("review/answers.tsv");
    let text = fs::read_to_string(&path).map_err(|error| format!("无法读取抽查记录: {error}"))?;
    let mut support = 0;
    let mut reject = 0;
    let mut unclear = 0;
    for line in text.lines().skip(1) {
        let mut fields = line.splitn(2, '\t');
        let _index = fields.next();
        match fields.next().unwrap_or_default() {
            "support" => support += 1,
            "reject" => reject += 1,
            "unclear" => unclear += 1,
            _ => {}
        }
    }
    if support + reject + unclear < item_count { return Err(format!("抽查未完成，已记录 {} / {} 项", support + reject + unclear, item_count)); }
    if reject > 0 || unclear > 0 { return Err(format!("抽查未达标，支持 {support}，不支持 {reject}，无法判断 {unclear}")); }
    let report = workspace.join("reports/report.md");
    let report_text = fs::read_to_string(&report).map_err(|error| format!("无法读取报告: {error}"))?;
    fs::write(report, report_text.replace("部分完成：待人工抽查", "全部完成")).map_err(|error| format!("无法更新报告: {error}"))?;
    Ok((support, reject, unclear))
}

fn escape_html(value: &str) -> String {
    value.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
