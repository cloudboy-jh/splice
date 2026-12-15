use std::path::Path;
use std::process::Command;

use crate::error::{Error, Result};

#[derive(Debug, Clone)]
pub struct MediaInfo {
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: Option<f64>,
    pub codec: String,
    pub has_audio: bool,
    pub audio_codec: Option<String>,
}

pub fn probe(path: &Path) -> Result<MediaInfo> {
    if !path.exists() {
        return Err(Error::with_fix(
            format!("{} does not exist", path.display()),
            "record or copy the take there first",
        ));
    }
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(path)
        .output()
        .map_err(|e| {
            Error::with_fix(
                format!("could not run ffprobe: {e}"),
                "install ffmpeg and put ffprobe on PATH",
            )
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let first = stderr.lines().next().unwrap_or("").trim();
        return Err(Error::with_fix(
            format!("ffprobe failed for {}: {first}", path.display()),
            "check the file is a readable video",
        ));
    }
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).map_err(|e| {
        Error::with_fix(
            format!("could not parse ffprobe output: {e}"),
            "run ffprobe manually on the file",
        )
    })?;

    let stream_duration = value["streams"].as_array().and_then(|streams| {
        streams
            .iter()
            .filter_map(|s| s["duration"].as_str())
            .filter_map(|s| s.parse::<f64>().ok())
            .reduce(f64::max)
    });
    let duration = value["format"]["duration"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .or(stream_duration)
        .ok_or_else(|| {
            Error::with_fix(
                format!("{} has no duration", path.display()),
                "the file may be truncated; re-export it",
            )
        })?;

    let streams = value["streams"].as_array().ok_or_else(|| {
        Error::with_fix(
            format!("{} has no streams", path.display()),
            "point \"source\" at a video file",
        )
    })?;
    let video = streams
        .iter()
        .find(|s| s["codec_type"] == "video")
        .ok_or_else(|| {
            Error::with_fix(
                format!("{} has no video stream", path.display()),
                "point \"source\" at a video file",
            )
        })?;

    let audio = streams.iter().find(|s| s["codec_type"] == "audio");

    Ok(MediaInfo {
        duration,
        width: video["width"].as_u64().unwrap_or(0) as u32,
        height: video["height"].as_u64().unwrap_or(0) as u32,
        fps: video["avg_frame_rate"].as_str().and_then(parse_rate),
        codec: video["codec_name"]
            .as_str()
            .unwrap_or("unknown")
            .to_string(),
        has_audio: audio.is_some(),
        audio_codec: audio
            .and_then(|s| s["codec_name"].as_str())
            .map(|s| s.to_string()),
    })
}

fn parse_rate(text: &str) -> Option<f64> {
    let (num, den) = text.split_once('/')?;
    let num: f64 = num.parse().ok()?;
    let den: f64 = den.parse().ok()?;
    if den == 0.0 {
        return None;
    }
    Some(num / den)
}
