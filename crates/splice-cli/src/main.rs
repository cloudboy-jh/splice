use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::{exit, Command};

use clap::{Parser, Subcommand};
use splice_core::actions::{self, Action};
use splice_core::beats::BeatsFile;
use splice_core::config::Demo;
use splice_core::error::{self, Error, Result};
use splice_core::probe::{self, MediaInfo};
use splice_core::timeline::{self, Ctx, Plan};
use splice_core::{audio, render};

mod mcp;
mod record;
mod setup;

#[derive(Parser)]
#[command(
    name = "splice",
    version,
    about = "Repeatable demo videos from a demo.json timeline"
)]
struct Cli {
    /// Machine-readable output
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Create demos/<slug> with a starter demo.json
    Init { slug: String },
    /// Extract audio, detect tempo/beats, write raw/beats.json
    Beats {
        input: String,
        #[arg(long, default_value = "demo.json")]
        demo: PathBuf,
        #[arg(long)]
        start: Option<f64>,
        #[arg(long)]
        duration: Option<f64>,
    },
    /// Capture a window to raw/video.mp4 and log actions
    Record {
        #[arg(long, default_value = "demo.json")]
        demo: PathBuf,
        #[arg(long)]
        window: Option<String>,
        #[arg(long)]
        script: Option<PathBuf>,
        #[arg(long)]
        cleanup: Option<String>,
        #[arg(long)]
        duration: Option<f64>,
        #[arg(long, default_value_t = 60)]
        fps: u32,
        /// List visible windows and exit
        #[arg(long)]
        list_windows: bool,
    },
    /// Compile demo.json into a timeline table, without rendering
    Plan {
        #[arg(default_value = "demo.json")]
        file: PathBuf,
    },
    /// Render one frame as PNG
    Still {
        #[arg(default_value = "demo.json")]
        file: PathBuf,
        #[arg(long)]
        at: f64,
        #[arg(long)]
        draft: bool,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Render a contact sheet of frames
    Strip {
        #[arg(default_value = "demo.json")]
        file: PathBuf,
        #[arg(long)]
        at: String,
        #[arg(long)]
        draft: bool,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Render the demo to MP4
    Render {
        #[arg(default_value = "demo.json")]
        file: PathBuf,
        #[arg(long)]
        draft: bool,
        /// Write the audio mix only (out/audio.wav)
        #[arg(long)]
        only_audio: bool,
        #[arg(long)]
        force: bool,
    },
    /// Check the rendered MP4 against the timeline
    Verify {
        #[arg(default_value = "demo.json")]
        file: PathBuf,
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Copy the final MP4 into a post folder
    Export {
        #[arg(default_value = "demo.json")]
        file: PathBuf,
        #[arg(long)]
        to: PathBuf,
        /// Optional shell command run after the copy (e.g. a screenshot tool)
        #[arg(long)]
        screenshot: Option<String>,
    },
    /// Append a labelled mark to the running recording session
    Mark {
        label: String,
        #[arg(long)]
        session: Option<PathBuf>,
    },
    /// Register splice with local MCP clients
    Setup {
        /// auto, omp, desktop, codex, or claude-code
        #[arg(long, default_value = "auto")]
        client: String,
        #[arg(long)]
        dry_run: bool,
        /// Override the home directory (tests, sandboxes)
        #[arg(long)]
        home: Option<PathBuf>,
    },
    /// Run as an MCP stdio server for agents
    Mcp {
        /// Print the client config JSON (command + args) and exit
        #[arg(long)]
        config: bool,
    },
    /// Check the local toolchain
    Doctor,
}

fn main() {
    exit(run());
}

fn run() -> i32 {
    let cli = Cli::parse();
    let json = cli.json;
    let result = match cli.cmd {
        Cmd::Init { slug } => cmd_init(&slug, json),
        Cmd::Beats {
            input,
            demo,
            start,
            duration,
        } => cmd_beats(&input, &demo, start, duration, json),
        Cmd::Record {
            demo,
            window,
            script,
            cleanup,
            duration,
            fps,
            list_windows,
        } => cmd_record(
            &demo,
            window,
            script,
            cleanup,
            duration,
            fps,
            list_windows,
            json,
        ),
        Cmd::Plan { file } => cmd_plan(&file, json),
        Cmd::Still {
            file,
            at,
            draft,
            out,
        } => cmd_still(&file, at, draft, out, json),
        Cmd::Strip {
            file,
            at,
            draft,
            out,
        } => cmd_strip(&file, &at, draft, out, json),
        Cmd::Render {
            file,
            draft,
            only_audio,
            force,
        } => cmd_render(&file, draft, only_audio, force, json),
        Cmd::Verify { file, output } => cmd_verify(&file, output, json),
        Cmd::Export {
            file,
            to,
            screenshot,
        } => cmd_export(&file, &to, screenshot.as_deref(), json),
        Cmd::Mark { label, session } => cmd_mark(&label, session.as_deref()),
        Cmd::Setup {
            client,
            dry_run,
            home,
        } => setup::run(setup::Options {
            client,
            dry_run,
            home,
        }),
        Cmd::Mcp { config } => {
            if config {
                mcp::config()
            } else {
                mcp::serve()
            }
        }
        Cmd::Doctor => cmd_doctor(json),
    };
    match result {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("error: {}", err.message);
            if let Some(fix) = err.fix {
                eprintln!("fix:   {fix}");
            }
            1
        }
    }
}

fn demo_and_dir(file: &Path) -> Result<(Demo, PathBuf)> {
    let demo = Demo::load(file)?;
    let dir = file
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    Ok((demo, dir))
}

struct Inputs {
    media: Option<MediaInfo>,
    beats: Option<BeatsFile>,
    actions: Option<Vec<Action>>,
}

fn load_inputs(dir: &Path, demo: &Demo) -> Result<Inputs> {
    let source = dir.join(&demo.source);
    let media = if source.exists() {
        Some(probe::probe(&source)?)
    } else {
        None
    };
    let beats = match demo.beats.as_deref() {
        Some(rel) => {
            let path = dir.join(rel);
            if path.exists() {
                Some(BeatsFile::load(&path)?)
            } else {
                None
            }
        }
        None => None,
    };
    let actions = match demo.actions.as_deref() {
        Some(rel) => {
            let path = dir.join(rel);
            if path.exists() {
                Some(actions::load_jsonl(&path)?)
            } else {
                None
            }
        }
        None => None,
    };
    Ok(Inputs {
        media,
        beats,
        actions,
    })
}

fn compile(demo: &Demo, inputs: &Inputs) -> Result<Plan> {
    timeline::compile(
        demo,
        &Ctx {
            source_duration: inputs.media.as_ref().map(|m| m.duration),
            beats: inputs.beats.as_ref(),
            actions: inputs.actions.as_deref(),
        },
    )
}

fn require_source(dir: &Path, demo: &Demo, inputs: &Inputs) -> Result<()> {
    if inputs.media.is_none() {
        return Err(Error::with_fix(
            format!("{} does not exist", dir.join(&demo.source).display()),
            "record the take first (`splice record --window <title>`), then re-run",
        ));
    }
    Ok(())
}

fn cmd_init(slug: &str, json: bool) -> Result<()> {
    validate_slug(slug)?;
    let dir = demos_root().join(slug);
    if dir.exists() {
        return Err(Error::with_fix(
            format!("{} already exists", dir.display()),
            "pick another slug, or delete that folder",
        ));
    }
    std::fs::create_dir_all(dir.join("raw")).map_err(|e| error::io(&dir, e))?;
    std::fs::create_dir_all(dir.join("out")).map_err(|e| error::io(&dir, e))?;
    let demo_path = dir.join("demo.json");
    let template = include_str!("../../../templates/demo.json").replace("{{slug}}", slug);
    std::fs::write(&demo_path, template).map_err(|e| error::io(&demo_path, e))?;

    if json {
        println!(
            "{}",
            serde_json::json!({ "demo": demo_path.display().to_string() })
        );
    } else {
        println!("{}", dir.display());
        println!("  demo.json  raw/  out/");
        println!(
            "next: put the take at {}, then run `splice plan {}`",
            dir.join("raw").join("video.mp4").display(),
            demo_path.display()
        );
    }
    Ok(())
}

fn cmd_beats(
    input: &str,
    demo_file: &Path,
    start: Option<f64>,
    duration: Option<f64>,
    json: bool,
) -> Result<()> {
    let (demo, dir) = demo_and_dir(demo_file)?;
    let music_rel = demo
        .music
        .as_ref()
        .map(|m| m.file.clone())
        .unwrap_or_else(|| "raw/music.wav".to_string());
    let music_path = dir.join(&music_rel);
    if let Some(parent) = music_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| error::io(parent, e))?;
    }

    let mut source = PathBuf::from(input);
    let mut temp: Option<PathBuf> = None;
    if input.starts_with("http://") || input.starts_with("https://") {
        let tmp = std::env::temp_dir().join(format!("splice-beats-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).map_err(|e| error::io(&tmp, e))?;
        let status = Command::new("yt-dlp")
            .args(["-f", "bestaudio", "--no-playlist", "-o"])
            .arg(tmp.join("audio.%(ext)s"))
            .arg(input)
            .status()
            .map_err(|e| {
                Error::with_fix(
                    format!("cannot run yt-dlp: {e}"),
                    "install yt-dlp, or pass a local audio file",
                )
            })?;
        if !status.success() {
            return Err(Error::with_fix(
                "yt-dlp failed".to_string(),
                "check the URL, or download the audio yourself",
            ));
        }
        source = std::fs::read_dir(&tmp)
            .map_err(|e| error::io(&tmp, e))?
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .find(|path| path.is_file())
            .ok_or_else(|| Error::new("yt-dlp produced no file"))?;
        temp = Some(tmp);
    }

    audio::extract_wav(&source, &music_path, start, duration)?;
    if let Some(tmp) = temp {
        let _ = std::fs::remove_dir_all(tmp);
    }

    let (samples, sample_rate) = audio::read_mono(&music_path)?;
    let beats = splice_core::beats::analyze(&samples, sample_rate)?;

    let beats_rel = demo
        .beats
        .clone()
        .unwrap_or_else(|| "raw/beats.json".to_string());
    let beats_path = dir.join(&beats_rel);
    if let Some(parent) = beats_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| error::io(parent, e))?;
    }
    let text = serde_json::to_string_pretty(&beats)
        .map_err(|e| Error::new(format!("cannot serialize beats: {e}")))?;
    std::fs::write(&beats_path, text).map_err(|e| error::io(&beats_path, e))?;

    if json {
        println!(
            "{}",
            serde_json::json!({
                "bpm": beats.bpm,
                "beats": beats.beats.len(),
                "music": music_path.display().to_string(),
                "beats_file": beats_path.display().to_string(),
            })
        );
    } else {
        println!(
            "{:.1} bpm · {} beats · {}",
            beats.bpm,
            beats.beats.len(),
            beats_path.display()
        );
    }
    Ok(())
}

fn cmd_record(
    demo_file: &Path,
    window: Option<String>,
    script: Option<PathBuf>,
    cleanup: Option<String>,
    duration: Option<f64>,
    fps: u32,
    list_windows: bool,
    json: bool,
) -> Result<()> {
    if list_windows {
        record::list(json)
    } else {
        let (demo, dir) = demo_and_dir(demo_file)?;
        record::run(record::Options {
            dir,
            demo,
            window,
            script,
            cleanup,
            duration,
            fps,
            json,
        })
    }
}

fn cmd_plan(file: &Path, json: bool) -> Result<()> {
    let (demo, dir) = demo_and_dir(file)?;
    let inputs = load_inputs(&dir, &demo)?;
    if inputs.media.is_none() && demo.segments.iter().any(|s| s.end == 0.0) {
        return Err(Error::with_fix(
            format!(
                "{} does not exist, and a segment uses \"out\": 0 (end of source)",
                dir.join(&demo.source).display()
            ),
            "record or copy the take there first, or set explicit \"out\" values",
        ));
    }
    let plan = compile(&demo, &inputs)?;

    if json {
        let text = serde_json::to_string_pretty(&plan).map_err(|e| {
            Error::with_fix(format!("could not serialize plan: {e}"), "report this")
        })?;
        println!("{text}");
        return Ok(());
    }

    for warning in &plan.warnings {
        eprintln!("warn: {warning}");
    }
    for segment in &plan.segments {
        print_segment(segment);
    }
    let music = plan
        .music
        .as_ref()
        .map(|m| format!(" · music from {:.2}s", m.start))
        .unwrap_or_default();
    let card = plan
        .end_card
        .as_ref()
        .map(|c| format!(" · end card {:.2}s", c.out_end - c.out_start))
        .unwrap_or_default();
    println!(
        "total {:.2}s · {}f @{}{}{}",
        plan.duration, plan.frames, plan.fps, music, card
    );
    Ok(())
}

fn print_segment(segment: &timeline::PlannedSegment) {
    let mut extras: Vec<String> = Vec::new();
    if let Some(zoom) = &segment.zoom {
        extras.push(format!("zoom {:.2}", zoom.scale));
    }
    if let Some(card) = segment.card {
        extras.push(format!("card {card:.2}"));
    }
    if segment.reversed {
        extras.push("reverse".to_string());
    }
    if let Some(beat) = segment.snapped_end_beat {
        extras.push(format!("snap beat {beat}"));
    }
    if let Some(caption) = &segment.caption {
        extras.push(format!("caption \"{}\"", truncate(caption, 24)));
    }
    let line = format!(
        "seg {:<2} {:>6.2}–{:<6.2} → {:>6.2}–{:<6.2} {:>4.1}×  {}",
        segment.index,
        segment.src_in,
        segment.src_out,
        segment.out_start,
        segment.out_end,
        segment.speed,
        extras.join(" · ")
    );
    println!("{}", line.trim_end());
}

fn cmd_still(file: &Path, at: f64, draft: bool, out: Option<PathBuf>, json: bool) -> Result<()> {
    let (demo, dir) = demo_and_dir(file)?;
    let inputs = load_inputs(&dir, &demo)?;
    require_source(&dir, &demo, &inputs)?;
    let plan = compile(&demo, &inputs)?;
    let out = out.unwrap_or_else(|| dir.join("out").join(format!("still-{at:.2}.png")));
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(|e| error::io(parent, e))?;
    }
    render::still(
        &dir,
        &demo,
        &plan,
        inputs.actions.as_deref(),
        at,
        draft,
        &out,
    )?;
    if json {
        println!(
            "{}",
            serde_json::json!({ "still": out.display().to_string() })
        );
    } else {
        println!("{}", out.display());
    }
    Ok(())
}

fn cmd_strip(file: &Path, at: &str, draft: bool, out: Option<PathBuf>, json: bool) -> Result<()> {
    let times: Vec<f64> = at
        .split(',')
        .map(|part| {
            part.trim().parse::<f64>().map_err(|_| {
                Error::with_fix(
                    format!("invalid time \"{part}\""),
                    "pass --at 0,3,6 with comma-separated seconds",
                )
            })
        })
        .collect::<Result<_>>()?;
    let (demo, dir) = demo_and_dir(file)?;
    let inputs = load_inputs(&dir, &demo)?;
    require_source(&dir, &demo, &inputs)?;
    let plan = compile(&demo, &inputs)?;
    let out = out.unwrap_or_else(|| dir.join("out").join("strip.png"));
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(|e| error::io(parent, e))?;
    }
    render::strip(
        &dir,
        &demo,
        &plan,
        inputs.actions.as_deref(),
        &times,
        draft,
        &out,
    )?;
    if json {
        println!(
            "{}",
            serde_json::json!({ "strip": out.display().to_string() })
        );
    } else {
        println!("{}", out.display());
    }
    Ok(())
}

fn cmd_render(file: &Path, draft: bool, only_audio: bool, force: bool, json: bool) -> Result<()> {
    let (demo, dir) = demo_and_dir(file)?;
    let inputs = load_inputs(&dir, &demo)?;
    require_source(&dir, &demo, &inputs)?;
    let plan = compile(&demo, &inputs)?;
    let out_dir = dir.join("out");
    std::fs::create_dir_all(&out_dir).map_err(|e| error::io(&out_dir, e))?;

    if only_audio {
        let target = out_dir.join("audio.wav");
        audio::mix(&target, None, &plan, &dir, true)?;
        if json {
            println!(
                "{}",
                serde_json::json!({ "audio": target.display().to_string(), "duration": plan.duration })
            );
        } else {
            println!("{:.2}s · {}", plan.duration, target.display());
        }
        return Ok(());
    }

    let target = out_dir.join(if draft { "draft.mp4" } else { "final.mp4" });
    if !force && is_current(&target, file, &dir.join(&demo.source)) {
        if json {
            println!(
                "{}",
                serde_json::json!({ "up_to_date": target.display().to_string() })
            );
        } else {
            println!("up-to-date {} (use --force to re-render)", target.display());
        }
        return Ok(());
    }

    let interactive = std::io::stderr().is_terminal() && !json;
    let mut progress = |done: u64, total: u64| {
        if interactive {
            eprint!("\r  {done}/{total} frames");
            if done == total {
                eprintln!();
            }
        }
    };
    let stats = render::render(
        &dir,
        &demo,
        &plan,
        inputs.actions.as_deref(),
        &target,
        draft,
        &mut progress,
    )?;

    if json {
        println!(
            "{}",
            serde_json::json!({
                "path": stats.path.display().to_string(),
                "frames": stats.frames,
                "elapsed": stats.elapsed,
                "bytes": stats.bytes,
                "duration": plan.duration,
            })
        );
    } else {
        println!(
            "{:.2}s · {}f · {:.1}s · {} · {}",
            plan.duration,
            stats.frames,
            stats.elapsed,
            human_bytes(stats.bytes),
            stats.path.display()
        );
    }
    Ok(())
}

fn cmd_verify(file: &Path, output: Option<PathBuf>, json: bool) -> Result<()> {
    let (demo, dir) = demo_and_dir(file)?;
    let inputs = load_inputs(&dir, &demo)?;
    let plan = compile(&demo, &inputs)?;
    let target = output.unwrap_or_else(|| dir.join("out").join("final.mp4"));
    if !target.exists() {
        return Err(Error::with_fix(
            format!("{} does not exist", target.display()),
            "run `splice render` first",
        ));
    }
    let info = probe::probe(&target)?;
    let expect_audio = plan.music.is_some() || !plan.sfx.is_empty();

    let mut checks = Vec::new();
    checks.push((
        "width",
        info.width == plan.width,
        format!("{} vs {}", info.width, plan.width),
    ));
    checks.push((
        "height",
        info.height == plan.height,
        format!("{} vs {}", info.height, plan.height),
    ));
    let fps_ok = info
        .fps
        .map(|fps| (fps - plan.fps as f64).abs() < 0.1)
        .unwrap_or(false);
    checks.push(("fps", fps_ok, format!("{:?} vs {}", info.fps, plan.fps)));
    checks.push((
        "duration",
        (info.duration - plan.duration).abs() < 0.15,
        format!("{:.2}s vs {:.2}s", info.duration, plan.duration),
    ));
    checks.push((
        "audio",
        info.has_audio == expect_audio,
        format!(
            "{:?} vs {}",
            info.audio_codec,
            if expect_audio { "audio" } else { "silent" }
        ),
    ));

    let failed: Vec<&(&str, bool, String)> = checks.iter().filter(|c| !c.1).collect();
    let ok = failed.is_empty();

    if json {
        let list: Vec<serde_json::Value> = checks
            .iter()
            .map(|(name, passed, detail)| {
                serde_json::json!({ "check": name, "ok": passed, "detail": detail })
            })
            .collect();
        println!(
            "{}",
            serde_json::json!({ "ok": ok, "path": target.display().to_string(), "checks": list })
        );
    } else if ok {
        println!(
            "ok · {}x{} · {}fps · {:.2}s · {} · {}",
            info.width,
            info.height,
            info.fps.unwrap_or(0.0),
            info.duration,
            info.audio_codec.as_deref().unwrap_or("silent"),
            target.display()
        );
    }

    if ok {
        return Ok(());
    }
    let details = failed
        .iter()
        .map(|(name, _, detail)| format!("{name}: {detail}"))
        .collect::<Vec<_>>()
        .join("; ");
    Err(Error::with_fix(
        format!("verify failed — {details}"),
        "re-render with `splice render`, or fix the segment timings",
    ))
}

fn cmd_export(file: &Path, to: &Path, screenshot: Option<&str>, json: bool) -> Result<()> {
    let (demo, dir) = demo_and_dir(file)?;
    let source = dir.join("out").join("final.mp4");
    if !source.exists() {
        return Err(Error::with_fix(
            format!("{} does not exist", source.display()),
            "run `splice render` first",
        ));
    }
    std::fs::create_dir_all(to).map_err(|e| error::io(to, e))?;
    let dest = to.join(format!("{}.mp4", demo.slug));
    std::fs::copy(&source, &dest).map_err(|e| error::io(&dest, e))?;

    let tweets = to.join("tweets.md");
    if !tweets.exists() {
        let body = format!(
            "# {}\n\n<one line about the demo>\n\nVideo: {}\n",
            demo.slug,
            dest.file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default()
        );
        std::fs::write(&tweets, body).map_err(|e| error::io(&tweets, e))?;
    }

    if let Some(cmd) = screenshot {
        let status = shell(cmd, &dest)?;
        if !status.success() {
            return Err(Error::with_fix(
                format!("screenshot command exited with {status}"),
                "check the --screenshot command",
            ));
        }
    }

    let bytes = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
    if json {
        println!(
            "{}",
            serde_json::json!({
                "video": dest.display().to_string(),
                "tweets": tweets.display().to_string(),
                "bytes": bytes,
            })
        );
    } else {
        println!(
            "✓ {}  {}",
            dest.file_name().unwrap_or_default().to_string_lossy(),
            human_bytes(bytes)
        );
        println!("✓ {}", tweets.display());
        println!("→ {}", to.display());
    }
    Ok(())
}

fn shell(command: &str, video: &Path) -> Result<std::process::ExitStatus> {
    #[cfg(windows)]
    let mut cmd = {
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", command]);
        cmd
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", command]);
        cmd
    };
    cmd.env("SPLICE_VIDEO", video);
    cmd.status()
        .map_err(|e| Error::with_fix(format!("cannot run command: {e}"), "check the command path"))
}

fn cmd_mark(label: &str, session: Option<&Path>) -> Result<()> {
    let session_path = session
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os("SPLICE_SESSION").map(PathBuf::from))
        .ok_or_else(|| {
            Error::with_fix(
                "no session file".to_string(),
                "run inside `splice record --script ...`, or pass --session raw/.session.json",
            )
        })?;
    let text = std::fs::read_to_string(&session_path).map_err(|e| error::io(&session_path, e))?;
    let session: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| Error::with_fix(format!("bad session file: {e}"), "re-run `splice record`"))?;
    let start = session["start_epoch"]
        .as_f64()
        .ok_or_else(|| Error::new("session file has no start_epoch"))?;
    let actions_path = session["actions"]
        .as_str()
        .ok_or_else(|| Error::new("session file has no actions path"))?;
    let now = now_epoch();
    let t = (now - start).max(0.0);
    let line = serde_json::json!({ "t": t, "type": "mark", "label": label });
    let path = PathBuf::from(actions_path);
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| error::io(&path, e))?;
    use std::io::Write;
    writeln!(file, "{line}").map_err(|e| error::io(&path, e))?;
    Ok(())
}

fn cmd_doctor(json: bool) -> Result<()> {
    let ffmpeg = tool_version("ffmpeg");
    let ffprobe = tool_version("ffprobe");
    let root = demos_root();
    let root_check = std::fs::create_dir_all(&root)
        .map_err(|e| error::io(&root, e))
        .and_then(|_| {
            let probe_file = root.join(".write-test");
            std::fs::write(&probe_file, b"").map_err(|e| error::io(&probe_file, e))?;
            std::fs::remove_file(&probe_file).map_err(|e| error::io(&probe_file, e))
        });
    let ok = ffmpeg.is_ok() && ffprobe.is_ok() && root_check.is_ok();

    if json {
        println!(
            "{}",
            serde_json::json!({
                "ok": ok,
                "ffmpeg": ffmpeg.as_ref().ok(),
                "ffprobe": ffprobe.as_ref().ok(),
                "demos": root.display().to_string(),
            })
        );
    } else {
        report("ffmpeg", &ffmpeg);
        report("ffprobe", &ffprobe);
        match &root_check {
            Ok(()) => println!("{:<8} {} (writable)", "demos", root.display()),
            Err(e) => println!("{:<8} {} — {}", "demos", root.display(), e.message),
        }
    }

    if ok {
        Ok(())
    } else {
        Err(Error::with_fix(
            "doctor found problems",
            "install the missing tools above, then re-run",
        ))
    }
}

fn report(name: &str, result: &Result<String>) {
    match result {
        Ok(version) => println!("{name:<8} {version}"),
        Err(e) => println!("{name:<8} MISSING — {}", e.message),
    }
}

fn tool_version(bin: &str) -> Result<String> {
    let output = Command::new(bin).arg("-version").output().map_err(|e| {
        Error::with_fix(
            format!("{bin} not usable: {e}"),
            format!("install {bin} and put it on PATH"),
        )
    })?;
    if !output.status.success() {
        return Err(Error::new(format!(
            "{bin} -version exited with {}",
            output.status
        )));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let first = text.lines().next().unwrap_or("").trim();
    let version = first.split_whitespace().nth(2).unwrap_or(first);
    Ok(version.chars().take(40).collect())
}

fn demos_root() -> PathBuf {
    std::env::var_os("SPLICE_DEMOS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("demos"))
}

fn validate_slug(slug: &str) -> Result<()> {
    let valid = !slug.is_empty()
        && slug.len() <= 64
        && !slug.starts_with('.')
        && slug
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if valid {
        Ok(())
    } else {
        Err(Error::with_fix(
            format!("invalid slug \"{slug}\""),
            "use lowercase letters, digits, dots, dashes (e.g. compi-0.10.2)",
        ))
    }
}

fn is_current(out: &Path, demo: &Path, source: &Path) -> bool {
    let out_time = std::fs::metadata(out).and_then(|m| m.modified()).ok();
    let demo_time = std::fs::metadata(demo).and_then(|m| m.modified()).ok();
    let source_time = std::fs::metadata(source).and_then(|m| m.modified()).ok();
    match (out_time, demo_time, source_time) {
        (Some(out_time), Some(demo_time), Some(source_time)) => {
            out_time >= demo_time && out_time >= source_time
        }
        _ => false,
    }
}

fn human_bytes(bytes: u64) -> String {
    if bytes >= 1_048_576 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    }
}

fn now_epoch() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}
