use std::path::PathBuf;
use std::process::{Command, Stdio};

use splice_core::config::Demo;
use splice_core::error::{self, Error, Result};

pub struct Options {
    pub dir: PathBuf,
    pub demo: Demo,
    pub window: Option<String>,
    pub script: Option<PathBuf>,
    pub cleanup: Option<String>,
    pub duration: Option<f64>,
    pub fps: u32,
    pub json: bool,
}

#[cfg(windows)]
pub fn run(opts: Options) -> Result<()> {
    use std::io::Write;
    use std::sync::atomic::Ordering;
    use std::sync::Arc;

    let window = match &opts.window {
        Some(needle) => win::find_window(needle)?,
        None => {
            return Err(Error::with_fix(
                "no --window given".to_string(),
                "run `splice record --list-windows` and pass --window <title substring>",
            ))
        }
    };

    let raw = opts.dir.join("raw");
    std::fs::create_dir_all(&raw).map_err(|e| error::io(&raw, e))?;
    let video_path = opts.dir.join(&opts.demo.source);
    if let Some(parent) = video_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| error::io(parent, e))?;
    }
    let actions_rel = opts
        .demo
        .actions
        .clone()
        .unwrap_or_else(|| "raw/actions.jsonl".to_string());
    let actions_path = opts.dir.join(&actions_rel);
    if let Some(parent) = actions_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| error::io(parent, e))?;
    }
    std::fs::write(&actions_path, b"").map_err(|e| error::io(&actions_path, e))?;

    let start = now_epoch();
    let session_path = raw.join(".session.json");
    let session = serde_json::json!({
        "start_epoch": start,
        "actions": actions_path.display().to_string(),
        "video": video_path.display().to_string(),
    });
    std::fs::write(&session_path, session.to_string()).map_err(|e| error::io(&session_path, e))?;

    let mut capture = Command::new("ffmpeg");
    capture.args([
        "-v",
        "error",
        "-y",
        "-f",
        "gdigrab",
        "-framerate",
        &opts.fps.to_string(),
        "-offset_x",
        &window.x.to_string(),
        "-offset_y",
        &window.y.to_string(),
        "-video_size",
        &format!("{}x{}", window.w, window.h),
        "-draw_mouse",
        "0",
        "-i",
        "desktop",
    ]);
    let vf = if window.w > 2560 {
        "scale=2560:-2"
    } else {
        "scale=trunc(iw/2)*2:trunc(ih/2)*2"
    };
    capture.args(["-vf", vf, "-fps_mode", "cfr"]);
    capture.args([
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-crf",
        "18",
        "-pix_fmt",
        "yuv420p",
        "-movflags",
        "+faststart",
    ]);
    capture
        .arg(&video_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    let mut child = capture.spawn().map_err(|e| {
        Error::with_fix(
            format!("cannot start ffmpeg capture: {e}"),
            "install ffmpeg and put it on PATH",
        )
    })?;

    if let Some(pipe) = child.stderr.take() {
        let log_path = raw.join("ffmpeg.log");
        std::thread::spawn(move || {
            use std::io::Read;
            let mut reader = pipe;
            let mut file = std::fs::File::create(log_path).ok();
            let mut buf = [0u8; 4096];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if let Some(file) = file.as_mut() {
                            let _ = file.write_all(&buf[..n]);
                        }
                    }
                }
            }
        });
    }

    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut exit_status = None;
    win::spawn_input_logger(
        actions_path.clone(),
        window.x,
        window.y,
        start,
        stop.clone(),
    );

    if let Some(script) = &opts.script {
        let status = Command::new("cmd")
            .args(["/C"])
            .arg(script)
            .env("SPLICE_SESSION", &session_path)
            .env("SPLICE_ACTIONS", &actions_path)
            .status()
            .map_err(|e| {
                Error::with_fix(
                    format!("cannot run director script: {e}"),
                    "pass a script that cmd.exe can run, e.g. direct.cmd",
                )
            })?;
        if !status.success() {
            eprintln!("warn: director script exited with {status}");
        }
        let tail = opts.duration.unwrap_or(1.0).max(0.0);
        std::thread::sleep(std::time::Duration::from_secs_f64(tail));
    } else {
        let deadline = opts.duration.map(|d| start + d);
        loop {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            if let Some(deadline) = deadline {
                if now_epoch() >= deadline {
                    break;
                }
            }
            if let Ok(Some(status)) = child.try_wait() {
                exit_status = Some(status);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    if let Some(stdin) = child.stdin.as_mut() {
        let _ = stdin.write_all(b"q");
        let _ = stdin.flush();
    }
    let wait_start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if wait_start.elapsed().as_secs_f64() > 5.0 {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(_) => break,
        }
    }

    let elapsed = (now_epoch() - start).max(0.0);

    if exit_status.map(|status| !status.success()).unwrap_or(false) {
        let log = std::fs::read_to_string(raw.join("ffmpeg.log")).unwrap_or_default();
        let tail: Vec<&str> = log.lines().rev().take(6).collect();
        let tail: Vec<&str> = tail.into_iter().rev().collect();
        return Err(Error::with_fix(
            format!("capture failed: {}", tail.join(" | ")),
            "check the window is visible and not minimized",
        ));
    }
    if std::fs::metadata(&video_path).map(|m| m.len()).unwrap_or(0) == 0 {
        return Err(Error::with_fix(
            "capture produced an empty file".to_string(),
            "check raw/ffmpeg.log, and make sure the window is on screen",
        ));
    }
    if let Some(cleanup) = &opts.cleanup {
        let _ = Command::new("cmd").args(["/C", cleanup]).status();
    }

    let meta = serde_json::json!({
        "window": {
            "title": window.title,
            "x": window.x,
            "y": window.y,
            "w": window.w,
            "h": window.h,
        },
        "fps": opts.fps,
        "start_epoch": start,
        "duration": elapsed,
        "file": video_path.display().to_string(),
    });
    let meta_path = raw.join("capture.meta.json");
    std::fs::write(
        &meta_path,
        serde_json::to_string_pretty(&meta).unwrap_or_default(),
    )
    .map_err(|e| error::io(&meta_path, e))?;

    let clicks = std::fs::read_to_string(&actions_path)
        .unwrap_or_default()
        .lines()
        .filter(|line| line.contains("\"click\""))
        .count();

    if opts.json {
        println!(
            "{}",
            serde_json::json!({
                "video": video_path.display().to_string(),
                "seconds": elapsed,
                "clicks": clicks,
                "window": window.title,
            })
        );
    } else {
        println!(
            "{} · {:.1}s · {} clicks",
            video_path.display(),
            elapsed,
            clicks
        );
    }
    Ok(())
}

#[cfg(windows)]
pub fn list(json: bool) -> Result<()> {
    let windows = win::list_windows()?;
    if json {
        let list: Vec<serde_json::Value> = windows
            .iter()
            .map(|w| {
                serde_json::json!({
                    "title": w.title,
                    "x": w.x,
                    "y": w.y,
                    "w": w.w,
                    "h": w.h,
                })
            })
            .collect();
        println!("{}", serde_json::json!({ "windows": list }));
    } else {
        for w in windows {
            println!("{:>5}x{:<5} {}", w.w, w.h, w.title);
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn run(_opts: Options) -> Result<()> {
    Err(Error::with_fix(
        "record is Windows-only in this build".to_string(),
        "macOS capture (ScreenCaptureKit) is the next milestone",
    ))
}

#[cfg(not(windows))]
pub fn list(_json: bool) -> Result<()> {
    Err(Error::with_fix(
        "window listing is Windows-only".to_string(),
        "macOS capture (ScreenCaptureKit) is the next milestone",
    ))
}

fn now_epoch() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

#[cfg(windows)]
mod win {
    use std::io::Write;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT, TRUE};
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClientRect, GetCursorPos, GetWindowTextLengthW, GetWindowTextW,
        IsWindowVisible,
    };

    use splice_core::error::{Error, Result};

    #[derive(Debug, Clone)]
    pub struct WindowInfo {
        pub title: String,
        pub x: i32,
        pub y: i32,
        pub w: i32,
        pub h: i32,
    }

    unsafe extern "system" fn enum_callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let list = &mut *(lparam as *mut Vec<WindowInfo>);
        if IsWindowVisible(hwnd) == 0 {
            return TRUE;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return TRUE;
        }
        let mut buffer = vec![0u16; (len + 1) as usize];
        let written = GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32);
        if written <= 0 {
            return TRUE;
        }
        let title = String::from_utf16_lossy(&buffer[..written as usize]);
        if title.trim().is_empty() {
            return TRUE;
        }
        let mut client = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetClientRect(hwnd, &mut client) == 0 {
            return TRUE;
        }
        let w = client.right - client.left;
        let h = client.bottom - client.top;
        if w < 320 || h < 240 {
            return TRUE;
        }
        let mut origin = POINT { x: 0, y: 0 };
        if ClientToScreen(hwnd, &mut origin) == 0 {
            return TRUE;
        }
        list.push(WindowInfo {
            title,
            x: origin.x,
            y: origin.y,
            w,
            h,
        });
        TRUE
    }

    pub fn list_windows() -> Result<Vec<WindowInfo>> {
        let mut list: Vec<WindowInfo> = Vec::new();
        let ok = unsafe {
            EnumWindows(
                Some(enum_callback),
                &mut list as *mut Vec<WindowInfo> as LPARAM,
            )
        };
        if ok == 0 && list.is_empty() {
            return Err(Error::with_fix(
                "could not enumerate windows".to_string(),
                "try running from a normal desktop session",
            ));
        }
        list.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
        Ok(list)
    }

    pub fn find_window(needle: &str) -> Result<WindowInfo> {
        let needle = needle.to_lowercase();
        let windows = list_windows()?;
        windows
            .iter()
            .find(|w| w.title.to_lowercase().contains(&needle))
            .cloned()
            .ok_or_else(|| {
                let sample: Vec<String> = windows.iter().take(5).map(|w| w.title.clone()).collect();
                Error::with_fix(
                    format!("no window title contains \"{needle}\""),
                    format!("available: {}", sample.join(" | ")),
                )
            })
    }

    fn cursor() -> (i32, i32) {
        let mut point = POINT { x: 0, y: 0 };
        let ok = unsafe { GetCursorPos(&mut point) };
        if ok == 0 {
            (0, 0)
        } else {
            (point.x, point.y)
        }
    }

    pub fn spawn_input_logger(
        actions: PathBuf,
        origin_x: i32,
        origin_y: i32,
        start: f64,
        stop: Arc<AtomicBool>,
    ) {
        std::thread::spawn(move || {
            let _ = rdev::listen(move |event| {
                use rdev::EventType;
                match event.event_type {
                    EventType::KeyPress(rdev::Key::F10) => {
                        stop.store(true, Ordering::SeqCst);
                    }
                    EventType::ButtonPress(rdev::Button::Left) => {
                        let (x, y) = cursor();
                        let t = super::now_epoch() - start;
                        if let Ok(mut file) = std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(&actions)
                        {
                            let _ = writeln!(
                                file,
                                "{{\"t\":{:.3},\"type\":\"click\",\"x\":{},\"y\":{}}}",
                                t,
                                x - origin_x,
                                y - origin_y
                            );
                        }
                    }
                    _ => {}
                }
            });
        });
    }
}
