use splice_core::actions::Action;
use splice_core::beats::{Beat, BeatsFile};
use splice_core::config::Demo;
use splice_core::timeline::{compile, Ctx};

const DEMO: &str = r#"{
  "slug": "t",
  "source": "video.mp4",
  "music": { "file": "music.wav", "offset": 0, "start": 0 },
  "segments": [
    { "in": 0.0, "out": 4.5, "speed": 1.0, "zoom": { "scale": 1.4, "at": "action:0" } },
    { "in": 4.5, "out": 9.0, "speed": 1.0, "card": 0.88, "snap_end_beat": 16 },
    { "in": 9.0, "out": 0.0, "speed": 6.0, "reverse": true, "caption": "No one touched the mouse." }
  ]
}"#;

fn beats() -> BeatsFile {
    BeatsFile {
        bpm: 120.0,
        duration: 30.0,
        beats: (0..32)
            .map(|i| Beat {
                index: i,
                t: i as f64 * 0.5,
                strength: 0.5,
                downbeat: i % 4 == 0,
            })
            .collect(),
    }
}

fn actions() -> Vec<Action> {
    vec![Action {
        t: 12.5,
        kind: "click".to_string(),
        label: Some("send prompt".to_string()),
        x: None,
        y: None,
        file: None,
    }]
}

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
}

#[test]
fn snaps_reverses_and_maps_action_refs() {
    let demo = Demo::parse(DEMO).unwrap();
    let beats = beats();
    let actions = actions();
    let ctx = Ctx {
        source_duration: Some(20.0),
        beats: Some(&beats),
        actions: Some(&actions),
    };
    let plan = compile(&demo, &ctx).unwrap();

    close(plan.segments[0].out_end, 4.5);
    // snap_end_beat 16 = 8.0s on the timeline, so the source out follows.
    close(plan.segments[1].out_end, 8.0);
    close(plan.segments[1].src_out, 8.0);
    // reverse segment runs the remaining 11s of source at 6x.
    close(plan.segments[2].out_start, 8.0);
    close(plan.segments[2].out_end, 8.0 + 11.0 / 6.0);
    close(plan.duration, 8.0 + 11.0 / 6.0);
    assert_eq!(plan.frames, 590);

    // action at 12.5s of source lands in the reversed 6x segment, so it plays
    // near the segment's end: 8.0 + (20 - 12.5) / 6.
    let zoom = plan.segments[0].zoom.as_ref().unwrap();
    close(zoom.at_out, 9.25);
    assert!(plan.warnings.is_empty());
}

#[test]
fn end_of_source_needs_a_duration() {
    let demo =
        Demo::parse(r#"{"slug":"t","source":"v.mp4","segments":[{"in":0,"out":0,"speed":1}]}"#)
            .unwrap();
    let err = compile(
        &demo,
        &Ctx {
            source_duration: None,
            beats: None,
            actions: None,
        },
    )
    .unwrap_err();
    assert!(
        err.message.contains("source duration is unknown"),
        "{}",
        err.message
    );
}

#[test]
fn out_past_source_end_clamps_with_warning() {
    let demo =
        Demo::parse(r#"{"slug":"t","source":"v.mp4","segments":[{"in":0,"out":30,"speed":1}]}"#)
            .unwrap();
    let plan = compile(
        &demo,
        &Ctx {
            source_duration: Some(20.0),
            beats: None,
            actions: None,
        },
    )
    .unwrap();
    close(plan.segments[0].src_out, 20.0);
    close(plan.duration, 20.0);
    assert_eq!(plan.warnings.len(), 1);
}

#[test]
fn snap_before_segment_start_is_rejected() {
    let demo = Demo::parse(DEMO).unwrap();
    let mut beats = beats();
    beats.beats[16].t = 3.0;
    let actions = actions();
    let err = compile(
        &demo,
        &Ctx {
            source_duration: Some(20.0),
            beats: Some(&beats),
            actions: Some(&actions),
        },
    )
    .unwrap_err();
    assert!(
        err.message.contains("before this segment starts"),
        "{}",
        err.message
    );
}

#[test]
fn end_card_and_masks_extend_the_timeline() {
    let demo = Demo::parse(
        r#"{"slug":"t","source":"v.mp4","segments":[{"in":0,"out":2,"speed":1}],
            "masks":[{"x":10,"y":20,"w":100,"h":50}],
            "end_card":{"duration":1.5,"title":"Done"}}"#,
    )
    .unwrap();
    let plan = compile(
        &demo,
        &Ctx {
            source_duration: Some(10.0),
            beats: None,
            actions: None,
        },
    )
    .unwrap();
    close(plan.duration, 3.5);
    assert_eq!(plan.frames, 210);
    let card = plan.end_card.as_ref().unwrap();
    close(card.out_start, 2.0);
    close(card.out_end, 3.5);
    assert_eq!(plan.masks.len(), 1);
    close(plan.masks[0].out_end, 2.0);
}

#[test]
fn out_before_in_is_rejected_by_schema() {
    let err =
        Demo::parse(r#"{"slug":"t","source":"v.mp4","segments":[{"in":5,"out":4,"speed":1}]}"#)
            .unwrap_err();
    assert!(err.message.contains("must be greater"), "{}", err.message);
}
