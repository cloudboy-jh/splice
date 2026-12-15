use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use splice_core::error::{Error, Result};

pub struct Options {
    pub client: String,
    pub dry_run: bool,
    pub home: Option<PathBuf>,
}

enum Kind {
    Omp,
    Desktop,
    Codex,
    ClaudeCode,
}

struct Target {
    kind: Kind,
    path: Option<PathBuf>,
    label: &'static str,
}

pub fn run(options: Options) -> Result<()> {
    let exe = std::env::current_exe()
        .map_err(|e| Error::new(format!("cannot find the splice binary: {e}")))?;
    let home = options.home.clone().unwrap_or_else(user_home);
    let targets = select(&options.client, &home)?;
    if targets.is_empty() {
        return Err(Error::with_fix(
            "no MCP clients found".to_string(),
            "pass --client omp|desktop|codex|claude-code, or paste `splice mcp --config` yourself",
        ));
    }

    let entry = json!({
        "type": "stdio",
        "command": exe.display().to_string(),
        "args": ["mcp"],
        "timeout": 0
    });

    for target in targets {
        match target.kind {
            Kind::ClaudeCode => {
                println!(
                    "{:<12} run: claude mcp add splice -- \"{}\" mcp",
                    target.label,
                    exe.display()
                );
            }
            Kind::Omp | Kind::Desktop => {
                let path = target.path.expect("json target has a path");
                let status = merge_json(&path, &entry, options.dry_run)?;
                println!("{:<12} {status}", target.label);
            }
            Kind::Codex => {
                let path = target.path.expect("codex target has a path");
                let status = merge_codex(&path, &exe, options.dry_run)?;
                println!("{:<12} {status}", target.label);
            }
        }
    }
    Ok(())
}

fn select(client: &str, home: &Path) -> Result<Vec<Target>> {
    let omp = || home.join(".omp").join("agent").join("mcp.json");
    let codex = || home.join(".codex").join("config.toml");
    let desktop = || desktop_config();

    let mut targets = Vec::new();
    match client {
        "auto" => {
            if home.join(".omp").exists() {
                targets.push(Target {
                    kind: Kind::Omp,
                    path: Some(omp()),
                    label: "omp",
                });
            }
            if home.join(".codex").exists() {
                targets.push(Target {
                    kind: Kind::Codex,
                    path: Some(codex()),
                    label: "codex",
                });
            }
            if let Some(path) = desktop() {
                if path.parent().map(|dir| dir.exists()).unwrap_or(false) {
                    targets.push(Target {
                        kind: Kind::Desktop,
                        path: Some(path),
                        label: "claude-desktop",
                    });
                }
            }
            if home.join(".claude").exists() {
                targets.push(Target {
                    kind: Kind::ClaudeCode,
                    path: None,
                    label: "claude-code",
                });
            }
        }
        "omp" => targets.push(Target {
            kind: Kind::Omp,
            path: Some(omp()),
            label: "omp",
        }),
        "codex" => targets.push(Target {
            kind: Kind::Codex,
            path: Some(codex()),
            label: "codex",
        }),
        "desktop" => targets.push(Target {
            kind: Kind::Desktop,
            path: Some(desktop().ok_or_else(|| {
                Error::with_fix(
                    "Claude Desktop config not found".to_string(),
                    "install Claude Desktop first, or register manually",
                )
            })?),
            label: "claude-desktop",
        }),
        "claude-code" => targets.push(Target {
            kind: Kind::ClaudeCode,
            path: None,
            label: "claude-code",
        }),
        other => {
            return Err(Error::with_fix(
                format!("unknown client \"{other}\""),
                "use auto, omp, desktop, codex, or claude-code",
            ))
        }
    }
    Ok(targets)
}

fn merge_json(path: &Path, entry: &Value, dry_run: bool) -> Result<String> {
    let existing = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(_) => "{}".to_string(),
    };
    let mut value: Value = serde_json::from_str(&existing).map_err(|e| {
        Error::with_fix(
            format!("{} is not valid JSON: {e}", path.display()),
            "fix or remove that file, then re-run `splice setup`",
        )
    })?;
    let root = value
        .as_object_mut()
        .ok_or_else(|| Error::new(format!("{} is not a JSON object", path.display())))?;
    let servers = root
        .entry("mcpServers")
        .or_insert_with(|| serde_json::json!({}));
    let map = servers.as_object_mut().ok_or_else(|| {
        Error::new(format!(
            "{}: \"mcpServers\" is not an object",
            path.display()
        ))
    })?;
    let changed = map.get("splice") != Some(entry);
    if !changed {
        return Ok(format!("already configured ({})", path.display()));
    }
    map.insert("splice".to_string(), entry.clone());
    if dry_run {
        return Ok(format!("would update {}", path.display()));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| splice_core::error::io(parent, e))?;
    }
    let mut text = serde_json::to_string_pretty(&value)
        .map_err(|e| Error::new(format!("cannot serialize config: {e}")))?;
    text.push('\n');
    std::fs::write(path, text).map_err(|e| splice_core::error::io(path, e))?;
    Ok(format!("updated {}", path.display()))
}

fn merge_codex(path: &Path, exe: &Path, dry_run: bool) -> Result<String> {
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    if existing.contains("[mcp_servers.splice]") {
        return Ok(format!(
            "already configured ({}); update the command there if the binary moved",
            path.display()
        ));
    }
    let command = exe.display().to_string().replace('\\', "/");
    let block = format!(
        "\n[mcp_servers.splice]\ncommand = '{}'\nargs = [\"mcp\"]\n",
        command
    );
    if dry_run {
        return Ok(format!("would append [mcp_servers.splice] to {}", path.display()));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| splice_core::error::io(parent, e))?;
    }
    let mut text = existing;
    if !text.ends_with('\n') && !text.is_empty() {
        text.push('\n');
    }
    text.push_str(&block);
    std::fs::write(path, text).map_err(|e| splice_core::error::io(path, e))?;
    Ok(format!("appended [mcp_servers.splice] to {}", path.display()))
}

fn user_home() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn desktop_config() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .map(|dir| dir.join("Claude").join("claude_desktop_config.json"))
    }
    #[cfg(target_os = "macos")]
    {
        Some(
            user_home()
                .join("Library")
                .join("Application Support")
                .join("Claude")
                .join("claude_desktop_config.json"),
        )
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Some(
            user_home()
                .join(".config")
                .join("Claude")
                .join("claude_desktop_config.json"),
        )
    }
}
