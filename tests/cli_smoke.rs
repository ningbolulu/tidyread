use std::fs;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn temporary_dir() -> std::path::PathBuf {
    let suffix = SystemTime::now().duration_since(UNIX_EPOCH).expect("clock").as_nanos();
    for attempt in 0..100 {
        let candidate = std::env::temp_dir().join(format!("tidyread-test-{}-{suffix}-{attempt}", std::process::id()));
        if std::fs::create_dir(&candidate).is_ok() {
            return candidate;
        }
    }
    panic!("unable to create a unique temporary directory")
}

#[test]
fn init_and_scan_fake_tree_are_read_only() {
    let root = temporary_dir();
    let workspace = root.join("workspace");
    let input = root.join("input");
    fs::create_dir_all(&input).expect("input");
    fs::write(input.join("sample.md"), "fake material\n").expect("sample");

    let binary = env!("CARGO_BIN_EXE_tidyread");
    let init = Command::new(binary).args(["init", "--workspace"]).arg(&workspace).output().expect("init");
    assert!(init.status.success(), "init failed: {}", String::from_utf8_lossy(&init.stderr));
    assert!(workspace.join("config.yaml").is_file());

    let scan = Command::new(binary)
        .args(["scan", "--workspace"])
        .arg(&workspace)
        .args(["--root"])
        .arg(&input)
        .output()
        .expect("scan");
    assert!(scan.status.success(), "scan failed: {}", String::from_utf8_lossy(&scan.stderr));
    let evidence = fs::read_to_string(workspace.join("evidence/scan.tsv")).expect("evidence");
    assert!(evidence.contains("sample.md"));
    assert!(input.join("sample.md").is_file(), "scan must not move input");

    fs::remove_dir_all(root).expect("cleanup");
}

#[test]
fn run_refuses_to_modify_files_before_apply_is_implemented() {
    let root = temporary_dir();
    let workspace = root.join("workspace");
    fs::create_dir_all(&workspace).expect("workspace");
    fs::write(workspace.join("config.yaml"), "model: demo\napi_key_env: KEY\n").expect("config");
    let binary = env!("CARGO_BIN_EXE_tidyread");
    let output = Command::new(binary).args(["run", "--workspace"]).arg(&workspace).args(["--root"]).arg(&root).output().expect("run");
    assert_eq!(output.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&output.stderr).contains("不会被修改"));
    fs::remove_dir_all(root).expect("cleanup");
}

#[test]
fn ollama_selection_does_not_require_a_secret_environment_variable() {
    let root = temporary_dir();
    let workspace = root.join("workspace");
    let binary = env!("CARGO_BIN_EXE_tidyread");
    let init = Command::new(binary)
        .args(["init", "--workspace"])
        .arg(&workspace)
        .args(["--provider", "ollama", "--model", "llama3.2"])
        .output()
        .expect("init");
    assert!(init.status.success(), "init failed: {}", String::from_utf8_lossy(&init.stderr));
    let doctor = Command::new(binary).args(["doctor", "--workspace"]).arg(&workspace).output().expect("doctor");
    assert!(doctor.status.success(), "ollama doctor failed: {}", String::from_utf8_lossy(&doctor.stderr));
    assert!(String::from_utf8_lossy(&doctor.stdout).contains("本地模型无需密钥"));
    fs::remove_dir_all(root).expect("cleanup");
}

#[test]
fn probe_checks_the_model_name_returned_by_the_provider() {
    use std::os::unix::fs::PermissionsExt;

    let root = temporary_dir();
    let workspace = root.join("workspace");
    let fake_bin = root.join("bin");
    fs::create_dir_all(&fake_bin).expect("fake bin");
    fs::create_dir_all(&workspace).expect("workspace");
    fs::write(
        workspace.join("config.yaml"),
        "model:\n  provider: openai_compat\n  base_url: https://example.test/v1\n  model: demo\n  api_key_env: DEMO_KEY\n",
    )
    .expect("config");
    let curl = fake_bin.join("curl");
    fs::write(
        &curl,
        "#!/bin/sh\ncase \"$*\" in\n  *chat/completions*) printf '%s' '{\"model\":\"demo\",\"choices\":[{\"message\":{\"content\":\"{\\\"summary\\\":\\\"ok\\\"}\"}}]}' ;;\n  *) printf '%s' '{\"data\":[{\"id\":\"demo\"}]}' ;;\nesac\n",
    )
    .expect("fake curl");
    let mut permissions = fs::metadata(&curl).expect("curl metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&curl, permissions).expect("curl permissions");

    let old_path = std::env::var("PATH").unwrap_or_default();
    let path = format!("{}:{old_path}", fake_bin.display());
    let binary = env!("CARGO_BIN_EXE_tidyread");
    let output = Command::new(binary)
        .args(["probe", "--workspace"])
        .arg(&workspace)
        .env("PATH", path)
        .env("DEMO_KEY", "test-only-key")
        .output()
        .expect("probe");
    assert!(output.status.success(), "probe failed: {}", String::from_utf8_lossy(&output.stderr));
    assert!(String::from_utf8_lossy(&output.stdout).contains("实际模型 demo"));

    let input = root.join("input.md");
    fs::write(&input, "假资料正文").expect("input");
    let summary = Command::new(binary)
        .args(["summarize", "--workspace"])
        .arg(&workspace)
        .args(["--file"])
        .arg(&input)
        .env("PATH", format!("{}:{old_path}", fake_bin.display()))
        .env("DEMO_KEY", "test-only-key")
        .output()
        .expect("summarize");
    assert!(summary.status.success(), "summarize failed: {}", String::from_utf8_lossy(&summary.stderr));
    assert!(String::from_utf8_lossy(&summary.stdout).contains("summary"));
    fs::remove_dir_all(root).expect("cleanup");
}

#[test]
fn openai_compatible_adapter_uses_a_local_http_endpoint() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    let root = temporary_dir();
    let workspace = root.join("workspace");
    let input = root.join("input.md");
    fs::create_dir_all(&workspace).expect("workspace");
    fs::write(&input, "本地 HTTP 假资料").expect("input");
    let listener = TcpListener::bind("127.0.0.1:0").expect("listener");
    let address = listener.local_addr().expect("address");
    let server = thread::spawn(move || {
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().expect("connection");
            let mut request = [0_u8; 16 * 1024];
            let size = stream.read(&mut request).expect("request");
            let request = String::from_utf8_lossy(&request[..size]);
            let body = if request.contains("/models") {
                r#"{"data":[{"id":"demo"}]}"#
            } else {
                r#"{"model":"demo","choices":[{"message":{"content":"{\"summary\":\"ok\"}"}}]}"#
            };
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).expect("response");
        }
    });
    fs::write(
        workspace.join("config.yaml"),
        format!("model:\n  provider: openai_compat\n  base_url: http://{}/v1\n  model: demo\n  api_key_env: DEMO_KEY\n", address),
    )
    .expect("config");

    let binary = env!("CARGO_BIN_EXE_tidyread");
    let probe = Command::new(binary)
        .args(["probe", "--workspace"])
        .arg(&workspace)
        .env("DEMO_KEY", "test-only-key")
        .output()
        .expect("probe");
    assert!(probe.status.success(), "probe failed: {}", String::from_utf8_lossy(&probe.stderr));
    assert!(String::from_utf8_lossy(&probe.stdout).contains("实际模型 demo"));
    let summarize = Command::new(binary)
        .args(["summarize", "--workspace"])
        .arg(&workspace)
        .args(["--file"])
        .arg(&input)
        .env("DEMO_KEY", "test-only-key")
        .output()
        .expect("summarize");
    assert!(summarize.status.success(), "summarize failed: {}", String::from_utf8_lossy(&summarize.stderr));
    assert!(String::from_utf8_lossy(&summarize.stdout).contains("summary"));
    server.join().expect("server");
    fs::remove_dir_all(root).expect("cleanup");
}

#[test]
fn plan_trial_apply_and_undo_preserve_the_original_hash() {
    use std::os::unix::fs::PermissionsExt;

    let root = temporary_dir();
    let workspace = root.join("workspace");
    let fake_bin = root.join("bin");
    let category_root = root.join("资料库");
    let input = root.join("input.md");
    fs::create_dir_all(&fake_bin).expect("fake bin");
    fs::create_dir_all(&workspace).expect("workspace");
    fs::write(&input, "可撤回的假资料\n").expect("input");
    let target = category_root.join("target.md");
    let config = format!(
        "model:\n  provider: openai_compat\n  base_url: https://example.test/v1\n  model: demo\n  api_key_env: DEMO_KEY\ncategories:\n  root: {}\n",
        category_root.display()
    );
    fs::write(workspace.join("config.yaml"), config).expect("config");
    let curl = fake_bin.join("curl");
    let inner = serde_json::json!({"action": "move", "target": target.display().to_string(), "reason": "测试分类"}).to_string();
    let response = serde_json::json!({"model": "demo", "choices": [{"message": {"content": inner}}]}).to_string();
    fs::write(&curl, format!("#!/bin/sh\nprintf '%s' '{}'\n", response)).expect("fake curl");
    let mut permissions = fs::metadata(&curl).expect("curl metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&curl, permissions).expect("curl permissions");
    let binary = env!("CARGO_BIN_EXE_tidyread");
    let path = format!("{}:{}", fake_bin.display(), std::env::var("PATH").unwrap_or_default());
    let plan = Command::new(binary)
        .args(["plan", "--workspace"])
        .arg(&workspace)
        .args(["--file"])
        .arg(&input)
        .env("PATH", &path)
        .env("DEMO_KEY", "test-only-key")
        .output()
        .expect("plan");
    assert!(plan.status.success(), "plan failed: {}", String::from_utf8_lossy(&plan.stderr));
    let plan_stdout = String::from_utf8_lossy(&plan.stdout);
    let sha = plan_stdout.lines().find_map(|line| line.strip_prefix("方案 SHA ")).expect("plan sha");

    let trial = Command::new(binary).args(["trial", "--workspace"]).arg(&workspace).args(["--plan-sha", sha]).output().expect("trial");
    assert!(trial.status.success(), "trial failed: {}", String::from_utf8_lossy(&trial.stderr));
    assert!(input.is_file());
    assert!(!target.is_file());

    let apply = Command::new(binary).args(["apply", "--workspace"]).arg(&workspace).args(["--plan-sha", sha]).output().expect("apply");
    assert!(apply.status.success(), "apply failed: {}", String::from_utf8_lossy(&apply.stderr));
    assert!(!input.is_file());
    assert!(target.is_file());
    let run_id = String::from_utf8_lossy(&apply.stdout).lines().find_map(|line| line.strip_prefix("运行 ID ")).expect("run id").to_owned();

    let undo = Command::new(binary).args(["undo", "--workspace"]).arg(&workspace).arg("--run").arg(&run_id).output().expect("undo");
    assert!(undo.status.success(), "undo failed: {}", String::from_utf8_lossy(&undo.stderr));
    assert!(input.is_file());
    assert!(!target.is_file());
    fs::remove_dir_all(root).expect("cleanup");
}

#[test]
fn apply_rejects_a_plan_target_outside_the_category_root() {
    use sha2::{Digest, Sha256};

    let root = temporary_dir();
    let workspace = root.join("workspace");
    let source = root.join("source.md");
    let category_root = root.join("资料库");
    let outside_target = root.join("outside.md");
    fs::create_dir_all(&workspace).expect("workspace");
    fs::write(&source, "越界测试假资料\n").expect("source");
    fs::write(
        workspace.join("config.yaml"),
        format!("model:\n  provider: ollama\n  base_url: http://127.0.0.1:11434\n  model: llama3.2\ncategories:\n  root: {}\n", category_root.display()),
    )
    .expect("config");
    fs::create_dir_all(workspace.join("reports")).expect("reports");
    let plan = format!("source\tsource_sha256\taction\ttarget\treason\n{}\tsha\tmove\t{}\t越界\n", source.display(), outside_target.display());
    let mut hasher = Sha256::new();
    hasher.update(plan.as_bytes());
    let plan_sha = format!("{:x}", hasher.finalize());
    fs::write(workspace.join("reports/plan.tsv"), plan).expect("plan");

    let binary = env!("CARGO_BIN_EXE_tidyread");
    let output = Command::new(binary)
        .args(["apply", "--workspace"])
        .arg(&workspace)
        .args(["--plan-sha", &plan_sha])
        .output()
        .expect("apply");
    assert_eq!(output.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&output.stderr).contains("越出分类根目录"));
    assert!(source.is_file(), "越界方案不得搬动原件");
    assert!(!outside_target.exists(), "越界目标不得被创建");
    fs::remove_dir_all(root).expect("cleanup");
}

#[test]
fn unattended_run_scans_classifies_moves_and_writes_a_report() {
    use std::os::unix::fs::PermissionsExt;

    let root = temporary_dir();
    let workspace = root.join("workspace");
    let fake_bin = root.join("bin");
    let category_root = root.join("资料库");
    let input_dir = root.join("input");
    let input = input_dir.join("input.md");
    let binary_input = input_dir.join("blob.bin");
    let target = category_root.join("run-target.md");
    fs::create_dir_all(&fake_bin).expect("fake bin");
    fs::create_dir_all(&workspace).expect("workspace");
    fs::create_dir_all(&input_dir).expect("input dir");
    fs::write(&input, "一键流程假资料\n").expect("input");
    fs::write(&binary_input, [0_u8, 1, 2, 255]).expect("binary input");
    let config = format!(
        "model:\n  provider: openai_compat\n  base_url: https://example.test/v1\n  model: demo\n  api_key_env: DEMO_KEY\ncategories:\n  root: {}\napply:\n  unattended: false\n",
        category_root.display()
    );
    fs::write(workspace.join("config.yaml"), config).expect("config");
    let inner = serde_json::json!({"action": "move", "target": target.display().to_string(), "reason": "测试一键流程"}).to_string();
    let response = serde_json::json!({"model": "demo", "choices": [{"message": {"content": inner}}]}).to_string();
    let curl = fake_bin.join("curl");
    fs::write(&curl, format!("#!/bin/sh\nprintf '%s' '{}'\n", response)).expect("fake curl");
    let mut permissions = fs::metadata(&curl).expect("curl metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&curl, permissions).expect("curl permissions");
    let binary = env!("CARGO_BIN_EXE_tidyread");
    let path = format!("{}:{}", fake_bin.display(), std::env::var("PATH").unwrap_or_default());
    let run = Command::new(binary)
        .args(["start", "--workspace"])
        .arg(&workspace)
        .args(["--root"])
        .arg(&input_dir)
        .env("PATH", path)
        .env("DEMO_KEY", "test-only-key")
        .output()
        .expect("run");
    assert!(run.status.success(), "run failed: {}", String::from_utf8_lossy(&run.stderr));
    assert!(!input.is_file());
    assert!(target.is_file());
    assert!(binary_input.is_file(), "unsupported binary must remain in place");
    let stdout = String::from_utf8_lossy(&run.stdout);
    let run_id = stdout.lines().find_map(|line| line.strip_prefix("运行 ID ")).expect("run id").to_owned();
    let report = fs::read_to_string(workspace.join("reports/report.md")).expect("report");
    assert!(report.contains("部分完成：待人工抽查"));
    let review_page = Command::new(binary).args(["review", "--workspace"]).arg(&workspace).output().expect("review page");
    assert!(review_page.status.success(), "review page failed: {}", String::from_utf8_lossy(&review_page.stderr));
    assert!(workspace.join("review/index.html").is_file());
    let record = Command::new(binary).args(["review", "--workspace"]).arg(&workspace).args(["--index", "1", "--result", "support"]).output().expect("review record");
    assert!(record.status.success(), "review record failed: {}", String::from_utf8_lossy(&record.stderr));
    let record_binary = Command::new(binary).args(["review", "--workspace"]).arg(&workspace).args(["--index", "2", "--result", "support"]).output().expect("binary review record");
    assert!(record_binary.status.success(), "binary review record failed: {}", String::from_utf8_lossy(&record_binary.stderr));
    let finalize = Command::new(binary).args(["review", "--workspace"]).arg(&workspace).arg("--finalize").output().expect("review finalize");
    assert!(finalize.status.success(), "review finalize failed: {}", String::from_utf8_lossy(&finalize.stderr));
    let accepted_report = fs::read_to_string(workspace.join("reports/report.md")).expect("accepted report");
    assert!(accepted_report.contains("全部完成"));
    let undo = Command::new(binary).args(["undo", "--workspace"]).arg(&workspace).arg("--run").arg(run_id).output().expect("undo");
    assert!(undo.status.success(), "undo failed: {}", String::from_utf8_lossy(&undo.stderr));
    assert!(input.is_file());
    assert!(!target.is_file());
    fs::remove_dir_all(root).expect("cleanup");
}

#[test]
fn ollama_native_adapter_uses_its_response_shape() {
    use std::os::unix::fs::PermissionsExt;

    let root = temporary_dir();
    let workspace = root.join("workspace");
    let fake_bin = root.join("bin");
    let input = root.join("input.md");
    fs::create_dir_all(&workspace).expect("workspace");
    fs::create_dir_all(&fake_bin).expect("fake bin");
    fs::write(&input, "模型适配假资料").expect("input");
    let curl = fake_bin.join("curl");
    fs::write(
        &curl,
        "#!/bin/sh\ncase \"$*\" in\n  */api/tags*) printf '%s' '{\"models\":[{\"name\":\"demo\"}]}' ;;\n  */api/chat*) printf '%s' '{\"model\":\"demo\",\"message\":{\"content\":\"{\\\"summary\\\":\\\"ok\\\"}\"}}' ;;\n  */models*) printf '%s' '{\"data\":[{\"id\":\"demo\"}]}' ;;\n  */messages*) printf '%s' '{\"model\":\"demo\",\"content\":[{\"type\":\"text\",\"text\":\"{\\\"summary\\\":\\\"ok\\\"}\"}]}' ;;\n  *) exit 1 ;;\nesac\n",
    )
    .expect("fake curl");
    let mut permissions = fs::metadata(&curl).expect("curl metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&curl, permissions).expect("curl permissions");
    let binary = env!("CARGO_BIN_EXE_tidyread");
    let path = format!("{}:{}", fake_bin.display(), std::env::var("PATH").unwrap_or_default());
    for (provider, base_url, key_line) in [("ollama", "http://ollama.test", "api_key_env: ")] {
        fs::write(workspace.join("config.yaml"), format!("model:\n  provider: {provider}\n  base_url: {base_url}\n  model: demo\n  {key_line}\n")).expect("config");
        let mut probe = Command::new(binary);
        probe.args(["probe", "--workspace"]).arg(&workspace).env("PATH", &path);
        let output = probe.output().expect("probe");
        assert!(output.status.success(), "{provider} probe failed: {}", String::from_utf8_lossy(&output.stderr));
        let mut summarize = Command::new(binary);
        summarize.args(["summarize", "--workspace"]).arg(&workspace).args(["--file"]).arg(&input).env("PATH", &path);
        let output = summarize.output().expect("summarize");
        assert!(output.status.success(), "{provider} summarize failed: {}", String::from_utf8_lossy(&output.stderr));
        assert!(String::from_utf8_lossy(&output.stdout).contains("summary"));
    }
    fs::remove_dir_all(root).expect("cleanup");
}
