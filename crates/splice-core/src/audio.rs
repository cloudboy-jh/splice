use std::path::Path;
use std::process::Command;

use crate::error::{Error, Result};
use crate::timeline::Plan;

pub fn extract_wav(
    input: &Path,
    out: &Path,
    start: Option<f64>,
    duration: Option<f64>,
) -> Result<()> {
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-v", "error", "-y", "-nostdin"]);
    if let Some(start) = start {
        cmd.args(["-ss", &format!("{start:.6}")]);
    }
    cmd.arg("-i")
        .arg(input)
        .args(["-vn", "-ac", "2", "-ar", "48000"]);
    if let Some(duration) = duration {
        cmd.args(["-t", &format!("{duration:.6}")]);
    }
    cmd.arg(out);
    let output = cmd
        .output()
        .map_err(|e| Error::with_fix(format!("cannot run ffmpeg: {e}"), "check ffmpeg on PATH"))?;
    if !output.status.success() {
        return Err(Error::with_fix(
            format!(
                "audio extraction failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
            "check the input is a readable audio or video file",
        ));
    }
    Ok(())
}

pub fn read_mono(path: &Path) -> Result<(Vec<f32>, u32)> {
    let mut reader = hound::WavReader::open(path).map_err(|e| {
        Error::with_fix(
            format!("cannot read {}: {e}", path.display()),
            "run `splice beats` to write a 48 kHz stereo WAV",
        )
    })?;
    let spec = reader.spec();
    let channels = spec.channels.max(1) as usize;
    let mut mono = Vec::new();
    match spec.sample_format {
        hound::SampleFormat::Float => {
            let mut sum = 0f32;
            let mut count = 0usize;
            for sample in reader.samples::<f32>() {
                sum += sample.map_err(|e| Error::new(format!("wav read failed: {e}")))?;
                count += 1;
                if count == channels {
                    mono.push(sum / channels as f32);
                    sum = 0.0;
                    count = 0;
                }
            }
        }
        hound::SampleFormat::Int => {
            let max = (1i64 << (spec.bits_per_sample - 1)) as f32;
            let mut sum = 0f32;
            let mut count = 0usize;
            for sample in reader.samples::<i32>() {
                sum +=
                    sample.map_err(|e| Error::new(format!("wav read failed: {e}")))? as f32 / max;
                count += 1;
                if count == channels {
                    mono.push(sum / channels as f32);
                    sum = 0.0;
                    count = 0;
                }
            }
        }
    }
    Ok((mono, spec.sample_rate))
}

/// Muxes the rendered video with music and SFX. `video = None` writes a WAV.
pub fn mix(out: &Path, video: Option<&Path>, plan: &Plan, dir: &Path, wav: bool) -> Result<()> {
    let duration = plan.duration;
    let mut inputs: Vec<String> = Vec::new();
    let mut chains: Vec<String> = Vec::new();
    let mut labels: Vec<String> = Vec::new();

    if let Some(video) = video {
        inputs.push(video.display().to_string());
    } else {
        inputs.push("anullsrc=r=48000:cl=stereo".to_string());
    }
    let mut next_input = 1usize;

    if let Some(music) = &plan.music {
        let path = dir.join(&music.file);
        if !path.exists() {
            return Err(Error::with_fix(
                format!("music file {} does not exist", path.display()),
                "run `splice beats <audio>` to write raw/music.wav, or fix \"music.file\"",
            ));
        }
        inputs.push(path.display().to_string());
        let fade_start = (duration - music.fade_out).max(0.0);
        let delay_ms = (music.start * 1000.0).round() as i64;
        chains.push(format!(
            "[{next_input}:a]atrim=start={:.6}:duration={:.6},asetpts=PTS-STARTPTS,adelay={delay_ms}:all=1,volume={:.2}dB,afade=t=out:st={fade_start:.6}:d={:.6}[m0]",
            music.offset, duration, music.gain_db, music.fade_out
        ));
        labels.push("[m0]".to_string());
        next_input += 1;
    }

    for (i, effect) in plan.sfx.iter().enumerate() {
        let path = dir.join(&effect.file);
        if !path.exists() {
            return Err(Error::with_fix(
                format!("sfx file {} does not exist", path.display()),
                "fix \"sfx[].file\" in demo.json",
            ));
        }
        inputs.push(path.display().to_string());
        let delay_ms = (effect.at_out * 1000.0).round() as i64;
        chains.push(format!(
            "[{next_input}:a]volume={:.2}dB,adelay={delay_ms}:all=1[s{i}]",
            effect.gain_db
        ));
        labels.push(format!("[s{i}]"));
        next_input += 1;
    }

    if labels.is_empty() {
        return Err(Error::with_fix(
            "nothing to mix".to_string(),
            "add \"music\" or \"sfx\" to demo.json, or render without audio",
        ));
    }

    let graph = if labels.len() == 1 {
        format!(
            "{};{}apad=whole_dur={:.6}[a]",
            chains.join(";"),
            labels[0],
            duration
        )
    } else {
        format!(
            "{};{}amix=inputs={}:duration=longest:normalize=0[mix];[mix]apad=whole_dur={:.6}[a]",
            chains.join(";"),
            labels.join(""),
            labels.len(),
            duration
        )
    };

    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-v", "error", "-y", "-nostdin"]);
    for (i, input) in inputs.iter().enumerate() {
        if i == 0 && video.is_none() {
            cmd.args(["-f", "lavfi", "-t", &format!("{duration:.6}")]);
        }
        cmd.arg("-i").arg(input);
    }
    if labels.len() == 1 {
        cmd.args(["-filter_complex", &graph, "-map", &labels[0]]);
    } else {
        cmd.args(["-filter_complex", &graph, "-map", "[a]"]);
    }
    if wav {
        cmd.args(["-vn", "-c:a", "pcm_s16le"]);
    } else {
        cmd.args([
            "-map",
            "0:v:0",
            "-c:v",
            "copy",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "-movflags",
            "+faststart",
            "-shortest",
        ]);
    }
    cmd.arg(out);
    let output = cmd
        .output()
        .map_err(|e| Error::with_fix(format!("cannot run ffmpeg: {e}"), "check ffmpeg on PATH"))?;
    if !output.status.success() {
        return Err(Error::with_fix(
            format!(
                "audio mix failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
            "check the music/SFX files and the mix settings in demo.json",
        ));
    }
    Ok(())
}
