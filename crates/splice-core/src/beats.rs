use std::f64::consts::PI;
use std::path::Path;

use rustfft::num_complex::Complex;
use rustfft::FftPlanner;
use serde::{Deserialize, Serialize};

use crate::error::{io, Error, Result};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct BeatsFile {
    pub bpm: f64,
    #[serde(default)]
    pub duration: f64,
    pub beats: Vec<Beat>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Beat {
    #[serde(default)]
    pub index: u32,
    pub t: f64,
    #[serde(default)]
    pub strength: f64,
    #[serde(default)]
    pub downbeat: bool,
}

impl BeatsFile {
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).map_err(|e| io(path, e))?;
        serde_json::from_str(&text).map_err(|e| {
            Error::with_fix(
                format!("{}: {e}", path.display()),
                "beats.json is written by `splice beats`; re-run it",
            )
        })
    }

    pub fn beat(&self, index: u32) -> Option<&Beat> {
        self.beats
            .iter()
            .find(|b| b.index == index)
            .or_else(|| self.beats.get(index as usize))
    }
}

/// Spectral-flux onset detection plus an autocorrelation tempo estimate.
pub fn analyze(samples: &[f32], sample_rate: u32) -> Result<BeatsFile> {
    let sr = sample_rate as f64;
    if samples.len() < (sample_rate as usize / 2) {
        return Err(Error::with_fix(
            "audio is shorter than 0.5s".to_string(),
            "give `splice beats` a longer track",
        ));
    }
    let win = 1024usize;
    let hop = 256usize;
    let bins = win / 2;
    let hann: Vec<f32> = (0..win)
        .map(|i| (0.5 - 0.5 * ((2.0 * PI * i as f64 / win as f64).cos())) as f32)
        .collect();
    let frames = (samples.len().saturating_sub(win)) / hop + 1;

    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(win);
    let mut buffer: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); win];
    let mut previous = vec![0f32; bins];
    let mut flux = Vec::with_capacity(frames);
    for f in 0..frames {
        let start = f * hop;
        for i in 0..win {
            buffer[i] = Complex::new(samples[start + i] * hann[i], 0.0);
        }
        fft.process(&mut buffer);
        let mut sum = 0f32;
        for b in 0..bins {
            let magnitude = buffer[b].norm();
            let diff = magnitude - previous[b];
            if diff > 0.0 {
                sum += diff;
            }
            previous[b] = magnitude;
        }
        flux.push(sum / bins as f32);
    }

    let flux_rate = sr / hop as f64;
    let mean_radius = ((0.25 * flux_rate).round() as usize).max(1);
    let mut prefix = vec![0f64; flux.len() + 1];
    for (i, value) in flux.iter().enumerate() {
        prefix[i + 1] = prefix[i] + *value as f64;
    }
    let mut onset = vec![0f32; flux.len()];
    for i in 0..flux.len() {
        let lo = i.saturating_sub(mean_radius);
        let hi = (i + mean_radius + 1).min(flux.len());
        let mean = ((prefix[hi] - prefix[lo]) / (hi - lo).max(1) as f64) as f32;
        onset[i] = (flux[i] - mean).max(0.0);
    }
    let peak = onset.iter().cloned().fold(0f32, f32::max);
    if peak <= 1e-9 {
        return Err(Error::with_fix(
            "no onsets found".to_string(),
            "the track may be silent or too quiet; check raw/music.wav",
        ));
    }
    for value in onset.iter_mut() {
        *value /= peak;
    }

    let mut candidates: Vec<(f64, f64)> = Vec::new();
    let mut bpm = 70.0f64;
    while bpm <= 190.0 {
        let lag = 60.0 / bpm * flux_rate;
        if lag >= 2.0 && lag < onset.len() as f64 {
            let mut score = 0f64;
            let mut count = 0u32;
            let mut i = 0usize;
            while (i as f64) + lag < onset.len() as f64 {
                let j = i as f64 + lag;
                let jf = j as usize;
                let frac = j - jf as f64;
                let b = if jf + 1 < onset.len() {
                    onset[jf] as f64 * (1.0 - frac) + onset[jf + 1] as f64 * frac
                } else {
                    onset[jf] as f64
                };
                score += onset[i] as f64 * b;
                count += 1;
                i += 1;
            }
            if count > 0 {
                candidates.push((bpm, score / count as f64));
            }
        }
        bpm += 0.25;
    }
    let best_index = candidates
        .iter()
        .enumerate()
        .max_by(|a, b| a.1 .1.total_cmp(&b.1 .1))
        .map(|(i, _)| i)
        .ok_or_else(|| Error::new("tempo search produced no candidates"))?;
    let mut best_bpm = candidates[best_index].0;
    if best_index > 0 && best_index + 1 < candidates.len() {
        let (x0, y0) = candidates[best_index - 1];
        let (x1, y1) = candidates[best_index];
        let (x2, y2) = candidates[best_index + 1];
        let denom = (x0 - x1) * (x0 - x2) * (x1 - x2);
        if denom.abs() > f64::EPSILON {
            let a = (x2 * (y1 - y0) + x1 * (y0 - y2) + x0 * (y2 - y1)) / denom;
            let b = (x2 * x2 * (y0 - y1) + x1 * x1 * (y2 - y0) + x0 * x0 * (y1 - y2)) / denom;
            let vertex = if a.abs() > f64::EPSILON {
                -b / (2.0 * a)
            } else {
                x1
            };
            if (vertex - x1).abs() <= 0.5 {
                best_bpm = vertex;
            }
        }
    }

    let lag = 60.0 / best_bpm * flux_rate;
    let lag_frames = lag.round().max(1.0) as usize;
    let mut best_phase = (0usize, -1.0f64);
    for phase in 0..lag_frames.min(onset.len()) {
        let mut score = 0f64;
        let mut k = phase;
        while k < onset.len() {
            score += onset[k] as f64;
            k += lag_frames;
        }
        if score > best_phase.1 {
            best_phase = (phase, score);
        }
    }

    let duration = samples.len() as f64 / sr;
    let mut beats = Vec::new();
    let mut index = best_phase.0;
    let mut beat_index = 0u32;
    while index < onset.len() {
        let t = index as f64 * hop as f64 / sr;
        if t >= duration {
            break;
        }
        beats.push(Beat {
            index: beat_index,
            t,
            strength: onset[index] as f64,
            downbeat: beat_index % 4 == 0,
        });
        beat_index += 1;
        index += lag_frames;
    }
    if beats.is_empty() {
        return Err(Error::new("no beat grid found"));
    }

    Ok(BeatsFile {
        bpm: best_bpm,
        duration,
        beats,
    })
}
