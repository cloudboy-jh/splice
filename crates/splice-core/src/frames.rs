use std::io::{BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use crate::error::{Error, Result};

fn ffmpeg_failed(stderr: &[u8]) -> Error {
    let text = String::from_utf8_lossy(stderr);
    let tail: Vec<&str> = text.lines().rev().take(8).collect();
    let tail: Vec<&str> = tail.into_iter().rev().collect();
    Error::with_fix(
        format!("ffmpeg failed: {}", tail.join(" | ")),
        "run the ffmpeg command by hand to see the full log",
    )
}

pub struct Decoder {
    child: Child,
    stdout: BufReader<ChildStdout>,
    frame_len: usize,
    pub width: u32,
    pub height: u32,
}

impl Decoder {
    pub fn open(
        path: &Path,
        start: f64,
        duration: f64,
        fps: f64,
        width: u32,
        height: u32,
    ) -> Result<Self> {
        let mut child = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-nostdin",
                "-ss",
                &format!("{start:.6}"),
                "-i",
            ])
            .arg(path)
            .args([
                "-t",
                &format!("{duration:.6}"),
                "-vf",
                &format!("fps={fps}"),
                "-f",
                "rawvideo",
                "-pix_fmt",
                "bgr24",
                "-",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                Error::with_fix(
                    format!("cannot start ffmpeg: {e}"),
                    "install ffmpeg and put it on PATH",
                )
            })?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| Error::new("ffmpeg stdout was not piped"))?;
        Ok(Self {
            stdout: BufReader::new(stdout),
            child,
            frame_len: (width as usize) * (height as usize) * 3,
            width,
            height,
        })
    }

    pub fn read(&mut self, buf: &mut Vec<u8>) -> Result<bool> {
        buf.clear();
        buf.resize(self.frame_len, 0);
        let mut filled = 0;
        while filled < self.frame_len {
            let n = self
                .stdout
                .read(&mut buf[filled..])
                .map_err(|e| Error::new(format!("ffmpeg pipe read failed: {e}")))?;
            if n == 0 {
                return Ok(false);
            }
            filled += n;
        }
        Ok(true)
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct Encoder {
    child: Child,
    stdin: Option<ChildStdin>,
    stderr: Option<std::thread::JoinHandle<Vec<u8>>>,
    width: u32,
    height: u32,
}

impl Encoder {
    pub fn open(
        path: &Path,
        width: u32,
        height: u32,
        fps: f64,
        preset: &str,
        crf: u32,
    ) -> Result<Self> {
        let mut child = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "-s",
                &format!("{width}x{height}"),
                "-r",
                &format!("{fps:.6}"),
                "-i",
                "-",
                "-an",
                "-c:v",
                "libx264",
                "-preset",
                preset,
                "-crf",
                &crf.to_string(),
                "-pix_fmt",
                "yuv420p",
                "-movflags",
                "+faststart",
            ])
            .arg(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                Error::with_fix(
                    format!("cannot start ffmpeg encoder: {e}"),
                    "install ffmpeg and put it on PATH",
                )
            })?;
        let stdin = child.stdin.take();
        let stderr = child.stderr.take().map(|mut pipe| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = pipe.read_to_end(&mut buf);
                buf
            })
        });
        Ok(Self {
            child,
            stdin,
            stderr,
            width,
            height,
        })
    }

    pub fn write(&mut self, frame: &[u8]) -> Result<()> {
        debug_assert_eq!(frame.len(), (self.width * self.height * 4) as usize);
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| Error::new("encoder stdin is closed"))?;
        stdin
            .write_all(frame)
            .map_err(|e| Error::new(format!("encoder pipe write failed: {e}")))
    }

    pub fn finish(mut self) -> Result<()> {
        drop(self.stdin.take());
        let status = self
            .child
            .wait()
            .map_err(|e| Error::new(format!("encoder wait failed: {e}")))?;
        let logs = self
            .stderr
            .take()
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default();
        if !status.success() {
            return Err(ffmpeg_failed(&logs));
        }
        Ok(())
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(handle) = self.stderr.take() {
            let _ = handle.join();
        }
    }
}

pub fn grab(path: &Path, t: f64, width: u32, height: u32) -> Result<Vec<u8>> {
    let expected = (width as usize) * (height as usize) * 3;
    let mut last_error = None;
    for attempt in 0..2 {
        let seek = (t - attempt as f64 * 0.05).max(0.0);
        match grab_once(path, seek, expected) {
            Ok(frame) => return Ok(frame),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| Error::new("could not decode a frame")))
}

fn grab_once(path: &Path, t: f64, expected: usize) -> Result<Vec<u8>> {
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-ss", &format!("{t:.6}"), "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "bgr24", "-"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| Error::with_fix(format!("cannot run ffmpeg: {e}"), "check ffmpeg on PATH"))?;
    if !output.status.success() {
        return Err(ffmpeg_failed(&output.stderr));
    }
    if output.stdout.len() != expected {
        return Err(Error::with_fix(
            format!(
                "ffmpeg returned {} bytes for one frame at {t:.2}s, expected {expected}",
                output.stdout.len()
            ),
            "check the source dimensions reported by ffprobe",
        ));
    }
    Ok(output.stdout)
}
