use splice_core::beats::analyze;

fn click_track(bpm: f64, seconds: f64, sample_rate: u32) -> Vec<f32> {
    let mut samples = vec![0f32; (seconds * sample_rate as f64) as usize];
    let period = 60.0 / bpm;
    let mut t = 0.0;
    while t < seconds {
        let start = (t * sample_rate as f64) as usize;
        let len = (sample_rate as f64 * 0.012) as usize;
        for i in 0..len {
            if start + i >= samples.len() {
                break;
            }
            let envelope = 1.0 - i as f32 / len as f32;
            samples[start + i] += envelope
                * (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / sample_rate as f32).sin();
        }
        t += period;
    }
    samples
}

#[test]
fn finds_tempo_and_grid() {
    let samples = click_track(120.0, 8.0, 48_000);
    let beats = analyze(&samples, 48_000).unwrap();
    assert!((beats.bpm - 120.0).abs() < 2.0, "bpm was {}", beats.bpm);
    assert!(beats.beats.len() >= 14, "only {} beats", beats.beats.len());
    for beat in &beats.beats {
        let nearest = (beat.t / 0.5).round() * 0.5;
        assert!(
            (beat.t - nearest).abs() < 0.06,
            "beat at {} is off the 0.5s grid",
            beat.t
        );
    }
}

#[test]
fn rejects_silence() {
    let samples = vec![0f32; 48_000 * 2];
    assert!(analyze(&samples, 48_000).is_err());
}
