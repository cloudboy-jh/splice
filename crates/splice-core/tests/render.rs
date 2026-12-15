use std::process::Command;

use splice_core::config::Demo;
use splice_core::timeline::{compile, Ctx};
use splice_core::{probe, render};

fn ffmpeg_available() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

#[test]
fn renders_still_and_short_video() {
    if !ffmpeg_available() {
        eprintln!("skip: ffmpeg is not on PATH");
        return;
    }
    let dir = std::env::temp_dir().join(format!("splice-render-test-{}", std::process::id()));
    let raw = dir.join("raw");
    std::fs::create_dir_all(&raw).unwrap();
    let source = raw.join("video.mp4");
    let status = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=30:duration=1",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&source)
        .status()
        .unwrap();
    assert!(status.success(), "could not create the test clip");

    let demo = Demo::parse(
        r#"{
            "slug": "t",
            "output": { "width": 320, "height": 180, "fps": 30 },
            "source": "raw/video.mp4",
            "segments": [ { "in": 0, "out": 1, "speed": 1, "card": 0.9, "caption": "hello" } ],
            "end_card": { "duration": 0.2, "title": "Done" }
        }"#,
    )
    .unwrap();
    let media = probe::probe(&source).unwrap();
    let plan = compile(
        &demo,
        &Ctx {
            source_duration: Some(media.duration),
            beats: None,
            actions: None,
        },
    )
    .unwrap();
    assert!((plan.duration - 1.2).abs() < 1e-6);

    let still = dir.join("still.png");
    render::still(&dir, &demo, &plan, None, 0.4, false, &still).unwrap();
    assert!(std::fs::metadata(&still).unwrap().len() > 1000);

    let out = dir.join("out.mp4");
    let stats = render::render(&dir, &demo, &plan, None, &out, false, &mut |_, _| {}).unwrap();
    assert_eq!(stats.frames, 36);
    let info = probe::probe(&out).unwrap();
    assert_eq!((info.width, info.height), (320, 180));
    assert!(
        (info.duration - 1.2).abs() < 0.2,
        "duration {}",
        info.duration
    );

    let _ = std::fs::remove_dir_all(&dir);
}
