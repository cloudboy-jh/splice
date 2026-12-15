use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_splice")
}

#[test]
fn speaks_mcp_over_stdio() {
    let mut child = Command::new(binary())
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn splice mcp");

    {
        let stdin = child.stdin.as_mut().expect("stdin");
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"2024-11-05","capabilities":{{}},"clientInfo":{{"name":"test","version":"1"}}}}}}"#
        )
        .unwrap();
        writeln!(stdin, r#"{{"jsonrpc":"2.0","id":2,"method":"tools/list"}}"#).unwrap();
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"nope","arguments":{{}}}}}}"#
        )
        .unwrap();
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","method":"notifications/initialized"}}"#
        )
        .unwrap();
    }
    drop(child.stdin.take());

    let mut reader = BufReader::new(child.stdout.take().expect("stdout"));
    let mut lines = Vec::new();
    for _ in 0..3 {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap() == 0 {
            break;
        }
        lines.push(line);
    }
    let _ = child.wait();

    assert_eq!(lines.len(), 3, "expected three responses, got {lines:?}");

    let init: serde_json::Value = serde_json::from_str(&lines[0]).unwrap();
    assert_eq!(init["result"]["serverInfo"]["name"], "splice");
    assert_eq!(init["result"]["protocolVersion"], "2024-11-05");

    let tools: serde_json::Value = serde_json::from_str(&lines[1]).unwrap();
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    for expected in [
        "init",
        "beats",
        "record",
        "plan",
        "still",
        "strip",
        "render",
        "verify",
        "export",
        "mark",
        "doctor",
        "list_windows",
    ] {
        assert!(names.contains(&expected), "missing tool {expected}");
    }

    let unknown: serde_json::Value = serde_json::from_str(&lines[2]).unwrap();
    assert_eq!(unknown["result"]["isError"], true);
}

#[test]
fn config_points_at_the_binary() {
    let output = Command::new(binary())
        .args(["mcp", "--config"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let command = value["mcpServers"]["splice"]["command"].as_str().unwrap();
    assert!(
        command.ends_with("splice") || command.ends_with("splice.exe"),
        "unexpected command {command}"
    );
    assert_eq!(value["mcpServers"]["splice"]["args"][0], "mcp");
}
