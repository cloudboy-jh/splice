use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use base64::Engine;
use serde_json::{json, Value};

use splice_core::error::{Error, Result};

const PROTOCOL: &str = "2024-11-05";

pub fn config() -> Result<()> {
    let exe = std::env::current_exe()
        .map_err(|e| Error::new(format!("cannot find the splice binary: {e}")))?;
    let config = json!({
        "mcpServers": {
            "splice": {
                "command": exe.display().to_string(),
                "args": ["mcp"]
            }
        }
    });
    println!("{}", serde_json::to_string_pretty(&config).unwrap());
    Ok(())
}

pub fn serve() -> Result<()> {
    let exe = std::env::current_exe()
        .map_err(|e| Error::new(format!("cannot find the splice binary: {e}")))?;
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();

    for line in stdin.lock().lines() {
        let line = line.map_err(|e| Error::new(format!("stdin read failed: {e}")))?;
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(line) {
            Ok(value) => value,
            Err(e) => {
                let _ = writeln!(
                    stdout,
                    "{}",
                    json!({
                        "jsonrpc": "2.0",
                        "id": Value::Null,
                        "error": { "code": -32700, "message": format!("parse error: {e}") }
                    })
                );
                let _ = stdout.flush();
                continue;
            }
        };

        let Some(id) = request.get("id").cloned() else {
            // Notifications (`notifications/initialized`, cancellations) need no reply.
            continue;
        };
        let method = request["method"].as_str().unwrap_or_default();

        let response = match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": PROTOCOL,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "splice", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": "Edit demo.json, then plan -> still/strip -> render --draft -> render -> verify -> export. Paths may be absolute. Reverse segments seek per frame: keep rewinds short."
                }
            }),
            "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": tool_specs() }
            }),
            "tools/call" => {
                let params = &request["params"];
                match call_tool(&exe, params) {
                    Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                    Err(err) => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": err.message }],
                            "isError": true
                        }
                    }),
                }
            }
            other => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("unknown method \"{other}\"") }
            }),
        };

        writeln!(stdout, "{response}")
            .map_err(|e| Error::new(format!("stdout write failed: {e}")))?;
        stdout
            .flush()
            .map_err(|e| Error::new(format!("stdout flush failed: {e}")))?;
    }
    Ok(())
}

struct ToolOutcome {
    payload: Value,
    is_error: bool,
}

fn call_tool(exe: &Path, params: &Value) -> Result<Value> {
    let name = params["name"].as_str().unwrap_or_default();
    let args = &params["arguments"];
    let mut image = false;

    let argv: Vec<String> = match name {
        "doctor" => vec!["doctor".into()],
        "list_windows" => vec!["record".into(), "--list-windows".into()],
        "init" => vec!["init".into(), required(args, "slug")?],
        "plan" => vec!["plan".into(), demo_arg(args)],
        "beats" => {
            let mut argv = vec![
                "beats".into(),
                required(args, "input")?,
                "--demo".into(),
                demo_arg(args),
            ];
            push_num(&mut argv, args, "start", "--start");
            push_num(&mut argv, args, "duration", "--duration");
            argv
        }
        "record" => {
            let mut argv = vec!["record".into(), "--demo".into(), demo_arg(args)];
            push_str(&mut argv, args, "window", "--window");
            push_str(&mut argv, args, "script", "--script");
            push_str(&mut argv, args, "cleanup", "--cleanup");
            push_num(&mut argv, args, "duration", "--duration");
            push_num(&mut argv, args, "fps", "--fps");
            argv
        }
        "still" => {
            image = true;
            let mut argv = vec![
                "still".into(),
                demo_arg(args),
                "--at".into(),
                required_num(args, "at")?,
            ];
            if args["draft"].as_bool().unwrap_or(false) {
                argv.push("--draft".into());
            }
            push_str(&mut argv, args, "out", "--out");
            argv
        }
        "strip" => {
            image = true;
            let mut argv = vec![
                "strip".into(),
                demo_arg(args),
                "--at".into(),
                required(args, "at")?,
            ];
            if args["draft"].as_bool().unwrap_or(false) {
                argv.push("--draft".into());
            }
            push_str(&mut argv, args, "out", "--out");
            argv
        }
        "render" => {
            let mut argv = vec!["render".into(), demo_arg(args)];
            if args["draft"].as_bool().unwrap_or(false) {
                argv.push("--draft".into());
            }
            if args["only_audio"].as_bool().unwrap_or(false) {
                argv.push("--only-audio".into());
            }
            if args["force"].as_bool().unwrap_or(false) {
                argv.push("--force".into());
            }
            argv
        }
        "verify" => {
            let mut argv = vec!["verify".into(), demo_arg(args)];
            push_str(&mut argv, args, "output", "--output");
            argv
        }
        "export" => {
            let mut argv = vec![
                "export".into(),
                demo_arg(args),
                "--to".into(),
                required(args, "to")?,
            ];
            push_str(&mut argv, args, "screenshot", "--screenshot");
            argv
        }
        "mark" => {
            let mut argv = vec!["mark".into(), required(args, "label")?];
            push_str(&mut argv, args, "session", "--session");
            argv
        }
        other => {
            return Err(Error::new(format!(
                "unknown tool \"{other}\"; call tools/list"
            )))
        }
    };

    let outcome = run_cli(exe, &argv)?;
    let mut content = vec![json!({
        "type": "text",
        "text": serde_json::to_string_pretty(&outcome.payload).unwrap_or_default(),
    })];

    if image {
        if let Some(path) = image_path(&outcome.payload) {
            match std::fs::read(&path) {
                Ok(bytes) => content.push(json!({
                    "type": "image",
                    "data": base64::engine::general_purpose::STANDARD.encode(bytes),
                    "mimeType": "image/png",
                })),
                Err(e) => return Err(Error::new(format!("cannot read {}: {e}", path.display()))),
            }
        }
    }

    Ok(json!({ "content": content, "isError": outcome.is_error }))
}

fn run_cli(exe: &Path, argv: &[String]) -> Result<ToolOutcome> {
    let output = Command::new(exe)
        .arg("--json")
        .args(argv)
        .output()
        .map_err(|e| Error::new(format!("cannot run splice: {e}")))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let trimmed = stdout.trim();

    if let Ok(payload) = serde_json::from_str::<Value>(trimmed) {
        let reported_failure = payload.get("ok") == Some(&Value::Bool(false));
        return Ok(ToolOutcome {
            payload,
            is_error: !output.status.success() || reported_failure,
        });
    }

    if output.status.success() {
        return Ok(ToolOutcome {
            payload: json!({ "text": trimmed }),
            is_error: false,
        });
    }

    let message = if stderr.trim().is_empty() {
        trimmed.to_string()
    } else {
        stderr.trim().to_string()
    };
    Err(Error::new(message))
}

fn image_path(payload: &Value) -> Option<PathBuf> {
    payload
        .get("still")
        .or_else(|| payload.get("strip"))
        .and_then(|value| value.as_str())
        .map(PathBuf::from)
}

fn demo_arg(args: &Value) -> String {
    args["demo"].as_str().unwrap_or("demo.json").to_string()
}

fn required_num(args: &Value, name: &str) -> Result<String> {
    if let Some(value) = args[name].as_f64() {
        return Ok(value.to_string());
    }
    if let Some(value) = args[name].as_str() {
        return Ok(value.to_string());
    }
    Err(Error::new(format!("missing required number \"{name}\"")))
}

fn required(args: &Value, name: &str) -> Result<String> {
    args[name]
        .as_str()
        .map(|value| value.to_string())
        .ok_or_else(|| Error::new(format!("missing required argument \"{name}\"")))
}

fn push_str(argv: &mut Vec<String>, args: &Value, name: &str, flag: &str) {
    if let Some(value) = args[name].as_str() {
        argv.push(flag.to_string());
        argv.push(value.to_string());
    }
}

fn push_num(argv: &mut Vec<String>, args: &Value, name: &str, flag: &str) {
    if let Some(value) = args[name].as_f64() {
        argv.push(flag.to_string());
        argv.push(value.to_string());
    }
}

fn tool_specs() -> Value {
    json!([
        {
            "name": "init",
            "description": "Create demos/<slug>/{demo.json,raw,out}. Returns the absolute demo.json path.",
            "inputSchema": {
                "type": "object",
                "properties": { "slug": { "type": "string", "description": "e.g. compi-0.10.2" } },
                "required": ["slug"]
            }
        },
        {
            "name": "beats",
            "description": "Extract 48 kHz audio and detect BPM/beats. Writes raw/music.wav and raw/beats.json next to the demo.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "input": { "type": "string", "description": "local audio/video path or URL (yt-dlp)" },
                    "demo": { "type": "string", "description": "path to demo.json" },
                    "start": { "type": "number" },
                    "duration": { "type": "number" }
                },
                "required": ["input"]
            }
        },
        {
            "name": "list_windows",
            "description": "List capturable windows as {title,w,h,x,y}. Use a title substring with record.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "record",
            "description": "Capture a window to the demo's source file (CFR 60, max width 2560) and log clicks to actions.jsonl. Stops on --duration or F10.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "demo": { "type": "string" },
                    "window": { "type": "string", "description": "title substring from list_windows" },
                    "script": { "type": "string", "description": "director script to run during capture" },
                    "cleanup": { "type": "string", "description": "command run after capture" },
                    "duration": { "type": "number", "description": "seconds; omit when the script or F10 stops it" },
                    "fps": { "type": "number" }
                },
                "required": ["window"]
            }
        },
        {
            "name": "plan",
            "description": "Compile demo.json to a timeline without rendering. Use this first after editing segments.",
            "inputSchema": {
                "type": "object",
                "properties": { "demo": { "type": "string" } }
            }
        },
        {
            "name": "still",
            "description": "Render one frame at a timeline second. Returns the PNG as image content, so you can look at it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "demo": { "type": "string" },
                    "at": { "type": "number" },
                    "draft": { "type": "boolean" },
                    "out": { "type": "string" }
                },
                "required": ["at"]
            }
        },
        {
            "name": "strip",
            "description": "Render a contact sheet of several timeline seconds. Returns one PNG grid.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "demo": { "type": "string" },
                    "at": { "type": "string", "description": "comma-separated seconds, e.g. 0,3,6" },
                    "draft": { "type": "boolean" },
                    "out": { "type": "string" }
                },
                "required": ["at"]
            }
        },
        {
            "name": "render",
            "description": "Render the demo. draft=true is fast (half res/fps); otherwise writes out/final.mp4.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "demo": { "type": "string" },
                    "draft": { "type": "boolean" },
                    "only_audio": { "type": "boolean" },
                    "force": { "type": "boolean" }
                }
            }
        },
        {
            "name": "verify",
            "description": "Check the rendered MP4 against the timeline (dims, fps, duration, audio). isError=true on mismatches.",
            "inputSchema": {
                "type": "object",
                "properties": { "demo": { "type": "string" }, "output": { "type": "string" } }
            }
        },
        {
            "name": "export",
            "description": "Copy out/final.mp4 to a post folder, scaffold tweets.md, optionally run a screenshot command.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "demo": { "type": "string" },
                    "to": { "type": "string" },
                    "screenshot": { "type": "string" }
                },
                "required": ["to"]
            }
        },
        {
            "name": "mark",
            "description": "Append a labelled mark at the current time of the running capture session.",
            "inputSchema": {
                "type": "object",
                "properties": { "label": { "type": "string" }, "session": { "type": "string" } },
                "required": ["label"]
            }
        },
        {
            "name": "doctor",
            "description": "Check ffmpeg/ffprobe and the demos directory.",
            "inputSchema": { "type": "object", "properties": {} }
        }
    ])
}
