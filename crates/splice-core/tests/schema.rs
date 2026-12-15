use splice_core::config::Demo;

const EXAMPLE: &str = include_str!("fixtures/demo.spec.json");

#[test]
fn spec_example_parses() {
    let demo = Demo::parse(EXAMPLE).unwrap();
    assert_eq!(demo.slug, "compi-0.10.2-motion");
    assert_eq!(demo.output.width, 1920);
    assert_eq!(demo.output.fps, 60);
    assert_eq!(demo.segments.len(), 3);
    assert_eq!(demo.segments[1].snap_end_beat, Some(16));
    assert!(demo.segments[2].reverse);
    assert_eq!(demo.segments[2].speed, 6.0);
    assert_eq!(demo.end_card.as_ref().unwrap().title, "Compi 0.10.2");
}

#[test]
fn unknown_key_names_the_field() {
    let text = EXAMPLE.replacen("\"out\": 0.0", "\"outt\": 0.0", 1);
    let err = Demo::parse(&text).unwrap_err();
    assert!(err.message.contains("unknown field"), "{}", err.message);
    assert!(err.message.contains("outt"), "{}", err.message);
}

#[test]
fn bad_ref_names_the_path() {
    let text = EXAMPLE.replacen("\"action:0\"", "\"zoom:0\"", 1);
    let err = Demo::parse(&text).unwrap_err();
    assert!(
        err.message.contains("segments[0].zoom.at"),
        "{}",
        err.message
    );
}

#[test]
fn odd_output_dimensions_rejected() {
    let text = EXAMPLE.replace("\"width\": 1920", "\"width\": 1921");
    let err = Demo::parse(&text).unwrap_err();
    assert!(err.message.contains("even"), "{}", err.message);
}

#[test]
fn speed_must_be_positive() {
    let text = EXAMPLE.replace("\"speed\": 1.0", "\"speed\": 0.0");
    let err = Demo::parse(&text).unwrap_err();
    assert!(err.message.contains("speed"), "{}", err.message);
}
