use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{io, Error, Result};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Action {
    pub t: f64,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub x: Option<f64>,
    #[serde(default)]
    pub y: Option<f64>,
    #[serde(default)]
    pub file: Option<String>,
}

pub fn load_jsonl(path: &Path) -> Result<Vec<Action>> {
    let text = std::fs::read_to_string(path).map_err(|e| io(path, e))?;
    let mut actions = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let action: Action = serde_json::from_str(line).map_err(|e| {
            Error::with_fix(
                format!("{}:{}: {e}", path.display(), i + 1),
                "actions.jsonl takes one JSON object per line: {\"t\":1.24,\"type\":\"click\",\"x\":412,\"y\":980}",
            )
        })?;
        actions.push(action);
    }
    Ok(actions)
}
