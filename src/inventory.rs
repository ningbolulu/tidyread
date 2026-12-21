use crate::ledger::{FileRecord, Ledger};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

pub struct ScanSummary {
    pub count: usize,
    pub output: PathBuf,
}

pub fn scan(root: &Path, workspace: &Path, ledger: &Ledger, output: &mut fs::File, scanned_at: &str) -> io::Result<ScanSummary> {
    let mut count = 0;
    write_tree(root, ledger, output, &mut count, scanned_at)?;
    Ok(ScanSummary { count, output: workspace.join("evidence/scan.tsv") })
}

fn write_tree(root: &Path, ledger: &Ledger, output: &mut fs::File, count: &mut usize, scanned_at: &str) -> io::Result<()> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.is_dir() {
            if should_skip_directory(&path) {
                continue;
            }
            write_tree(&path, ledger, output, count, scanned_at)?;
        } else if metadata.is_file() {
            let kind = file_kind(&path);
            let (sha256, state, reason) = match sha256_file(&path) {
                Ok(hash) => {
                    let (state, reason) = protected_reason(&path);
                    (hash, state.to_owned(), reason.map(str::to_owned))
                }
                Err(error) => (String::new(), "no_permission".to_owned(), Some(error.to_string())),
            };
            let mtime_ns = metadata.modified().ok().and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map(|duration| duration.as_nanos() as i128).unwrap_or_default();
            let record = FileRecord { path: path.to_string_lossy().into_owned(), kind: kind.to_owned(), size: metadata.len(), mtime_ns, sha256: sha256.clone(), state: state.clone(), reason: reason.clone() };
            ledger.record_file(&record, scanned_at).map_err(sqlite_io)?;
            writeln!(output, "{}\t{}\t{}\t{}\t{}", record.path, kind, metadata.len(), sha256, state)?;
            *count += 1;
        }
    }
    Ok(())
}

pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 { break; }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn file_kind(path: &Path) -> &str {
    match path.extension().and_then(|extension| extension.to_str()).unwrap_or_default().to_ascii_lowercase().as_str() {
        "md" | "markdown" => "markdown",
        "txt" | "csv" | "tsv" | "json" | "yaml" | "yml" => "text",
        "pdf" => "pdf",
        "png" | "jpg" | "jpeg" | "webp" => "image",
        _ => "file",
    }
}

fn should_skip_directory(path: &Path) -> bool {
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    name == ".git" || name == ".tidyread-quarantine" || name == "node_modules" || name == ".venv" || name == "venv" || name.starts_with('.')
}

pub fn protected_reason(path: &Path) -> (&'static str, Option<&'static str>) {
    let has_git = path.components().any(|component| component.as_os_str() == ".git");
    let has_environment = path.components().any(|component| matches!(component.as_os_str().to_str(), Some(".venv" | "venv" | "conda")));
    if has_git { ("protected", Some("git repository")) }
    else if has_environment { ("protected", Some("runtime environment")) }
    else if path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with('.')) { ("protected", Some("hidden file")) }
    else { ("included", None) }
}

pub fn is_protected(path: &Path) -> bool {
    protected_reason(path).0 == "protected"
}

fn sqlite_io(error: rusqlite::Error) -> io::Error {
    io::Error::other(error.to_string())
}
