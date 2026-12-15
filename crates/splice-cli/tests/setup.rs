use std::path::PathBuf;
use std::process::Command;

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_splice")
}

fn temp_home(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "splice-setup-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn registers_omp_and_is_idempotent() {
    let home = temp_home("omp");
    let output = Command::new(binary())
        .args(["setup", "--client", "omp", "--home"])
        .arg(&home)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let path = home.join(".omp").join("agent").join("mcp.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    let command = value["mcpServers"]["splice"]["command"].as_str().unwrap();
    assert!(command.ends_with("splice") || command.ends_with("splice.exe"));
    assert_eq!(value["mcpServers"]["splice"]["args"][0], "mcp");

    let second = Command::new(binary())
        .args(["setup", "--client", "omp", "--home"])
        .arg(&home)
        .output()
        .unwrap();
    assert!(second.status.success());
    let again = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text, again, "second run should not rewrite the file");

    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn dry_run_writes_nothing() {
    let home = temp_home("dry");
    let output = Command::new(binary())
        .args(["setup", "--client", "omp", "--dry-run", "--home"])
        .arg(&home)
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(!home.join(".omp").join("agent").join("mcp.json").exists());
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn appends_codex_toml_without_touching_existing_keys() {
    let home = temp_home("codex");
    let dir = home.join(".codex");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");
    std::fs::write(&path, "model = \"gpt-5\"\n").unwrap();

    let output = Command::new(binary())
        .args(["setup", "--client", "codex", "--home"])
        .arg(&home)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("model = \"gpt-5\""));
    assert!(text.contains("[mcp_servers.splice]"));
    assert!(text.contains("args = [\"mcp\"]"));
    let _ = std::fs::remove_dir_all(&home);
}
