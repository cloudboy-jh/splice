use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Demo {
    pub slug: String,
    #[serde(default)]
    pub output: Output,
    pub source: String,
    #[serde(default)]
    pub actions: Option<String>,
    #[serde(default)]
    pub beats: Option<String>,
    #[serde(default)]
    pub music: Option<Music>,
    #[serde(default)]
    pub camera: Camera,
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub segments: Vec<Segment>,
    #[serde(default)]
    pub sfx: Vec<Sfx>,
    #[serde(default)]
    pub masks: Vec<Mask>,
    #[serde(default)]
    pub end_card: Option<EndCard>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Output {
    #[serde(default = "default_width")]
    pub width: u32,
    #[serde(default = "default_height")]
    pub height: u32,
    #[serde(default = "default_fps")]
    pub fps: u32,
}

impl Default for Output {
    fn default() -> Self {
        Self {
            width: default_width(),
            height: default_height(),
            fps: default_fps(),
        }
    }
}

fn default_width() -> u32 {
    1920
}
fn default_height() -> u32 {
    1080
}
fn default_fps() -> u32 {
    60
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Segment {
    #[serde(rename = "in")]
    pub start: f64,
    #[serde(rename = "out")]
    pub end: f64,
    #[serde(default = "unit_speed")]
    pub speed: f64,
    #[serde(default)]
    pub reverse: bool,
    #[serde(default)]
    pub zoom: Option<Zoom>,
    #[serde(default)]
    pub card: Option<f64>,
    #[serde(default)]
    pub caption: Option<String>,
    #[serde(default)]
    pub cursor_trail: bool,
    #[serde(default)]
    pub snap_end_beat: Option<u32>,
}

fn unit_speed() -> f64 {
    1.0
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Zoom {
    pub scale: f64,
    #[serde(default)]
    pub at: Option<TimeRef>,
    #[serde(default)]
    pub x: Option<f64>,
    #[serde(default)]
    pub y: Option<f64>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Music {
    pub file: String,
    #[serde(default)]
    pub start: TimeRef,
    #[serde(default)]
    pub offset: f64,
    #[serde(default)]
    pub gain_db: f64,
    #[serde(default)]
    pub fade_out: f64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Camera {
    #[serde(default = "default_stiffness")]
    pub stiffness: f64,
    #[serde(default = "default_damping")]
    pub damping: f64,
    #[serde(default = "default_mass")]
    pub mass: f64,
    #[serde(default = "default_true")]
    pub snap_on_cut: bool,
    #[serde(default)]
    pub keys: Vec<CameraKey>,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            stiffness: default_stiffness(),
            damping: default_damping(),
            mass: default_mass(),
            snap_on_cut: true,
            keys: Vec::new(),
        }
    }
}

fn default_true() -> bool {
    true
}
fn default_stiffness() -> f64 {
    200.0
}
fn default_damping() -> f64 {
    40.0
}
fn default_mass() -> f64 {
    2.25
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CameraKey {
    pub at: TimeRef,
    pub scale: f64,
    #[serde(default)]
    pub x: Option<f64>,
    #[serde(default)]
    pub y: Option<f64>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Sfx {
    pub t: TimeRef,
    pub file: String,
    #[serde(default)]
    pub gain_db: f64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Mask {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    #[serde(default = "default_mask_color")]
    pub color: String,
    #[serde(rename = "in", default)]
    pub start: Option<TimeRef>,
    #[serde(rename = "out", default)]
    pub end: Option<TimeRef>,
}

fn default_mask_color() -> String {
    "#000000".to_string()
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EndCard {
    pub duration: f64,
    #[serde(default)]
    pub logo: Option<String>,
    pub title: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub bg_blur: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum TimeRef {
    Num(f64),
    Expr(String),
}

impl Default for TimeRef {
    fn default() -> Self {
        TimeRef::Num(0.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Ref {
    Seconds(f64),
    Beat(u32),
    Action(String),
}

impl Ref {
    pub fn parse(text: &str) -> Result<Ref> {
        if let Some(rest) = text.strip_prefix("beat:") {
            let n = rest.trim().parse::<u32>().map_err(|_| {
                Error::with_fix(
                    format!("invalid beat ref \"{text}\""),
                    "use \"beat:8\" with a beat index from beats.json",
                )
            })?;
            return Ok(Ref::Beat(n));
        }
        if let Some(rest) = text.strip_prefix("t:") {
            let t = rest.trim().parse::<f64>().map_err(|_| {
                Error::with_fix(
                    format!("invalid time ref \"{text}\""),
                    "use \"t:4.2\" for seconds",
                )
            })?;
            return Ok(Ref::Seconds(t));
        }
        if let Some(rest) = text.strip_prefix("action:") {
            let key = rest.trim();
            if key.is_empty() {
                return Err(Error::with_fix(
                    "empty action ref".to_string(),
                    "use \"action:3\" (index) or \"action:send prompt\" (label)",
                ));
            }
            return Ok(Ref::Action(key.to_string()));
        }
        Err(Error::with_fix(
            format!("unknown time ref \"{text}\""),
            "use seconds (4.2), \"t:4.2\", \"beat:8\", or \"action:send prompt\"",
        ))
    }
}

impl TimeRef {
    pub fn to_ref(&self) -> Result<Ref> {
        match self {
            TimeRef::Num(n) => {
                if !n.is_finite() {
                    return Err(Error::with_fix(
                        "time must be a finite number".to_string(),
                        "check demo.json for null/NaN values",
                    ));
                }
                Ok(Ref::Seconds(*n))
            }
            TimeRef::Expr(text) => Ref::parse(text),
        }
    }
}

impl Demo {
    pub fn parse(text: &str) -> Result<Self> {
        let mut de = serde_json::Deserializer::from_str(text);
        let demo: Demo = serde_path_to_error::deserialize(&mut de).map_err(|e| {
            let path = e.path().to_string();
            let message = if path.is_empty() || path == "." {
                e.inner().to_string()
            } else {
                format!("{path}: {}", e.inner())
            };
            Error::with_fix(message, "demo.json must match the schema in spec.md")
        })?;
        demo.validate()?;
        Ok(demo)
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).map_err(|e| {
            Error::with_fix(
                format!("cannot read {}: {e}", path.display()),
                "check the path, or run `splice init <slug>`",
            )
        })?;
        Self::parse(&text).map_err(|e| Error {
            message: format!("{}: {}", path.display(), e.message),
            fix: e.fix,
        })
    }

    fn validate(&self) -> Result<()> {
        if self.slug.trim().is_empty() {
            return Err(Error::with_fix(
                "slug is empty".to_string(),
                "set \"slug\" to a short name, e.g. \"compi-0.10.2\"",
            ));
        }
        if self.slug.contains(['/', '\\']) {
            return Err(Error::with_fix(
                format!("slug \"{}\" contains a path separator", self.slug),
                "use letters, digits, dots, dashes",
            ));
        }
        if self.source.trim().is_empty() {
            return Err(Error::with_fix(
                "source is empty".to_string(),
                "set \"source\" to the recorded take, e.g. \"raw/video.mp4\"",
            ));
        }
        let out = &self.output;
        if out.width == 0 || out.height == 0 {
            return Err(Error::new("output dimensions must be positive"));
        }
        if out.width % 2 != 0 || out.height % 2 != 0 {
            return Err(Error::with_fix(
                format!(
                    "output {}x{} is odd; H.264 yuv420p needs even dimensions",
                    out.width, out.height
                ),
                "round each dimension down to an even number",
            ));
        }
        if !(1..=240).contains(&out.fps) {
            return Err(Error::with_fix(
                format!("output fps {} is out of range", out.fps),
                "use 24–120",
            ));
        }
        if self.segments.is_empty() {
            return Err(Error::with_fix(
                "no segments".to_string(),
                "add at least one, e.g. {\"in\": 0, \"out\": 0}",
            ));
        }

        for (i, seg) in self.segments.iter().enumerate() {
            let at = format!("segments[{i}]");
            if !seg.start.is_finite() || seg.start < 0.0 {
                return Err(Error::with_fix(
                    format!("{at}.in must be a non-negative number"),
                    "check demo.json",
                ));
            }
            if !seg.end.is_finite() || seg.end < 0.0 {
                return Err(Error::with_fix(
                    format!("{at}.out must be a non-negative number (0 = end of source)"),
                    "check demo.json",
                ));
            }
            if seg.end != 0.0 && seg.end <= seg.start {
                return Err(Error::with_fix(
                    format!(
                        "{at}.out ({}) must be greater than .in ({})",
                        seg.end, seg.start
                    ),
                    "set \"out\" to a later timestamp, or 0 for the end of the source",
                ));
            }
            if !seg.speed.is_finite() || seg.speed <= 0.0 {
                return Err(Error::with_fix(
                    format!("{at}.speed must be positive"),
                    "use a number like 1.0, 2.0, or 10.0",
                ));
            }
            if let Some(card) = seg.card {
                if !(0.0..=1.0).contains(&card) {
                    return Err(Error::with_fix(
                        format!("{at}.card must be between 0 and 1"),
                        "0.88 leaves 12% padding",
                    ));
                }
            }
            if let Some(caption) = &seg.caption {
                if caption.trim().is_empty() {
                    return Err(Error::new(format!("{at}.caption is empty")));
                }
            }
            if let Some(zoom) = &seg.zoom {
                if !zoom.scale.is_finite() || zoom.scale <= 0.0 {
                    return Err(Error::new(format!("{at}.zoom.scale must be positive")));
                }
                if let Some(at_ref) = &zoom.at {
                    at_ref
                        .to_ref()
                        .map_err(|e| Error::at_path(&format!("{at}.zoom.at"), e))?;
                }
            }
        }

        if let Some(music) = &self.music {
            if music.file.trim().is_empty() {
                return Err(Error::with_fix(
                    "music.file is empty".to_string(),
                    "point it at raw/music.wav",
                ));
            }
            music
                .start
                .to_ref()
                .map_err(|e| Error::at_path("music.start", e))?;
            if !music.offset.is_finite() || music.offset < 0.0 {
                return Err(Error::new("music.offset must be a non-negative number"));
            }
            if !music.fade_out.is_finite() || music.fade_out < 0.0 {
                return Err(Error::new("music.fade_out must be a non-negative number"));
            }
        }

        if !self.camera.stiffness.is_finite() || self.camera.stiffness <= 0.0 {
            return Err(Error::new("camera.stiffness must be positive"));
        }
        if !self.camera.damping.is_finite() || self.camera.damping < 0.0 {
            return Err(Error::new("camera.damping must be non-negative"));
        }
        if !self.camera.mass.is_finite() || self.camera.mass <= 0.0 {
            return Err(Error::new("camera.mass must be positive"));
        }
        for (i, key) in self.camera.keys.iter().enumerate() {
            let at = format!("camera.keys[{i}]");
            key.at
                .to_ref()
                .map_err(|e| Error::at_path(&format!("{at}.at"), e))?;
            if !key.scale.is_finite() || key.scale <= 0.0 {
                return Err(Error::new(format!("{at}.scale must be positive")));
            }
        }

        for (i, sfx) in self.sfx.iter().enumerate() {
            if sfx.file.trim().is_empty() {
                return Err(Error::new(format!("sfx[{i}].file is empty")));
            }
            sfx.t
                .to_ref()
                .map_err(|e| Error::at_path(&format!("sfx[{i}].t"), e))?;
        }

        for (i, mask) in self.masks.iter().enumerate() {
            let at = format!("masks[{i}]");
            if !(mask.w.is_finite() && mask.h.is_finite()) || mask.w <= 0.0 || mask.h <= 0.0 {
                return Err(Error::new(format!("{at}.w/.h must be positive")));
            }
            if let Some(start) = &mask.start {
                start
                    .to_ref()
                    .map_err(|e| Error::at_path(&format!("{at}.in"), e))?;
            }
            if let Some(end) = &mask.end {
                end.to_ref()
                    .map_err(|e| Error::at_path(&format!("{at}.out"), e))?;
            }
        }

        if let Some(card) = &self.end_card {
            if !card.duration.is_finite() || card.duration <= 0.0 {
                return Err(Error::new("end_card.duration must be positive"));
            }
            if card.title.trim().is_empty() {
                return Err(Error::new("end_card.title is empty"));
            }
        }

        Ok(())
    }
}
