use serde::Serialize;

use crate::actions::Action;
use crate::beats::BeatsFile;
use crate::config::{Demo, Ref};
use crate::error::{Error, Result};

pub struct Ctx<'a> {
    pub source_duration: Option<f64>,
    pub beats: Option<&'a BeatsFile>,
    pub actions: Option<&'a [Action]>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Plan {
    pub slug: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub source: String,
    pub duration: f64,
    pub frames: u64,
    pub segments: Vec<PlannedSegment>,
    pub sfx: Vec<PlannedSfx>,
    pub music: Option<PlannedMusic>,
    pub camera_keys: Vec<PlannedCameraKey>,
    pub snap_on_cut: bool,
    pub masks: Vec<PlannedMask>,
    pub end_card: Option<PlannedEndCard>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlannedSegment {
    pub index: usize,
    pub src_in: f64,
    pub src_out: f64,
    pub out_start: f64,
    pub out_end: f64,
    pub speed: f64,
    pub reversed: bool,
    pub caption: Option<String>,
    pub card: Option<f64>,
    pub cursor_trail: bool,
    pub zoom: Option<PlannedZoom>,
    pub snapped_end_beat: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlannedZoom {
    pub scale: f64,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub at_out: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlannedCameraKey {
    pub at_out: f64,
    pub scale: f64,
    pub x: Option<f64>,
    pub y: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlannedSfx {
    pub at_out: f64,
    pub file: String,
    pub gain_db: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlannedMusic {
    pub file: String,
    pub start: f64,
    pub offset: f64,
    pub gain_db: f64,
    pub fade_out: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlannedMask {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub color: String,
    pub out_start: f64,
    pub out_end: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlannedEndCard {
    pub out_start: f64,
    pub out_end: f64,
    pub title: String,
    pub subtitle: Option<String>,
    pub logo: Option<String>,
    pub bg_blur: bool,
}

pub fn compile(demo: &Demo, ctx: &Ctx<'_>) -> Result<Plan> {
    let fps = demo.output.fps as f64;
    let music_cfg = demo.music.as_ref();
    let offset = music_cfg.map(|m| m.offset).unwrap_or(0.0);
    let music_start = match music_cfg {
        Some(music) => match music.start.to_ref()? {
            Ref::Seconds(t) if t.is_finite() && t >= 0.0 => t,
            Ref::Seconds(_) => {
                return Err(Error::with_fix(
                    "music.start must be a non-negative time".to_string(),
                    "use a number like 0 or \"t:2.5\"",
                ))
            }
            _ => {
                return Err(Error::with_fix(
                    "music.start must be a time in seconds".to_string(),
                    "beat refs here would be circular; use \"t:2.5\" or a number",
                ))
            }
        },
        None => 0.0,
    };

    let mut warnings = Vec::new();
    let mut segments: Vec<PlannedSegment> = Vec::with_capacity(demo.segments.len());
    let mut cursor = 0.0f64;

    for (i, seg) in demo.segments.iter().enumerate() {
        let label = format!("segments[{i}]");
        let src_in = seg.start;
        let src_out = if seg.end == 0.0 {
            ctx.source_duration.ok_or_else(|| {
                Error::with_fix(
                    format!(
                        "{label}.out = 0 (to end of source), but the source duration is unknown"
                    ),
                    "point \"source\" at a readable video, or set an explicit \"out\"",
                )
            })?
        } else {
            seg.end
        };
        if src_out <= src_in {
            return Err(Error::with_fix(
                format!("{label}: out {src_out:.2}s must be after in {src_in:.2}s"),
                "set \"out\" to a later timestamp, or 0 for the end of the source",
            ));
        }

        let speed = seg.speed;
        let mut out_end = cursor + (src_out - src_in) / speed;
        let mut src_end_used = src_out;

        if let Some(beat_index) = seg.snap_end_beat {
            let beat_out = beat_output_time(beat_index, ctx, offset, music_start, &label)?;
            if beat_out <= cursor + 1e-6 {
                return Err(Error::with_fix(
                    format!(
                        "{label}.snap_end_beat: beat:{beat_index} lands at {beat_out:.2}s, before this segment starts at {cursor:.2}s"
                    ),
                    "snap to a later beat, or move the music start",
                ));
            }
            out_end = beat_out;
            src_end_used = src_in + (out_end - cursor) * speed;
        }

        if let Some(duration) = ctx.source_duration {
            if src_end_used > duration + 1e-3 {
                if seg.snap_end_beat.is_some() {
                    return Err(Error::with_fix(
                        format!(
                            "{label}: snapping to beat pushes the source out to {src_end_used:.2}s, past the source end ({duration:.2}s)"
                        ),
                        "use an earlier beat, or trim the take",
                    ));
                }
                warnings.push(format!(
                    "{label}: out {src_end_used:.2}s is past the source end ({duration:.2}s); clamping"
                ));
                src_end_used = duration;
                out_end = cursor + (src_end_used - src_in) / speed;
            }
        }
        if src_end_used <= src_in {
            return Err(Error::with_fix(
                format!("{label}: empty after clamping to the source end"),
                "shorten the segment or extend the take",
            ));
        }

        segments.push(PlannedSegment {
            index: i + 1,
            src_in,
            src_out: src_end_used,
            out_start: cursor,
            out_end,
            speed,
            reversed: seg.reverse,
            caption: seg.caption.clone(),
            card: seg.card,
            cursor_trail: seg.cursor_trail,
            zoom: None,
            snapped_end_beat: seg.snap_end_beat,
        });
        cursor = out_end;
    }

    for (i, seg) in demo.segments.iter().enumerate() {
        if let Some(zoom) = &seg.zoom {
            let at_out = match &zoom.at {
                Some(at) => resolve_output_time(
                    &at.to_ref()?,
                    ctx,
                    offset,
                    music_start,
                    &segments,
                    &format!("segments[{i}].zoom.at"),
                )?,
                None => segments[i].out_start,
            };
            segments[i].zoom = Some(PlannedZoom {
                scale: zoom.scale,
                x: zoom.x,
                y: zoom.y,
                at_out,
            });
        }
    }

    let body_duration = segments.last().map(|s| s.out_end).unwrap_or(0.0);

    let mut camera_keys = Vec::with_capacity(demo.camera.keys.len());
    for (i, key) in demo.camera.keys.iter().enumerate() {
        let at_out = resolve_output_time(
            &key.at.to_ref()?,
            ctx,
            offset,
            music_start,
            &segments,
            &format!("camera.keys[{i}].at"),
        )?;
        camera_keys.push(PlannedCameraKey {
            at_out,
            scale: key.scale,
            x: key.x,
            y: key.y,
        });
    }
    camera_keys.sort_by(|a, b| a.at_out.total_cmp(&b.at_out));

    let mut masks = Vec::with_capacity(demo.masks.len());
    for (i, mask) in demo.masks.iter().enumerate() {
        let start = match &mask.start {
            Some(value) => resolve_output_time(
                &value.to_ref()?,
                ctx,
                offset,
                music_start,
                &segments,
                &format!("masks[{i}].in"),
            )?,
            None => 0.0,
        };
        let end = match &mask.end {
            Some(value) => resolve_output_time(
                &value.to_ref()?,
                ctx,
                offset,
                music_start,
                &segments,
                &format!("masks[{i}].out"),
            )?,
            None => body_duration,
        };
        if end <= start {
            return Err(Error::with_fix(
                format!("masks[{i}].out must be after .in"),
                "fix the mask window",
            ));
        }
        masks.push(PlannedMask {
            x: mask.x,
            y: mask.y,
            w: mask.w,
            h: mask.h,
            color: mask.color.clone(),
            out_start: start,
            out_end: end,
        });
    }

    let end_card = demo.end_card.as_ref().map(|card| PlannedEndCard {
        out_start: body_duration,
        out_end: body_duration + card.duration,
        title: card.title.clone(),
        subtitle: card.subtitle.clone(),
        logo: card.logo.clone(),
        bg_blur: card.bg_blur,
    });
    let duration = end_card
        .as_ref()
        .map(|card| card.out_end)
        .unwrap_or(body_duration);

    let mut sfx = Vec::with_capacity(demo.sfx.len());
    for (i, effect) in demo.sfx.iter().enumerate() {
        let at_out = resolve_output_time(
            &effect.t.to_ref()?,
            ctx,
            offset,
            music_start,
            &segments,
            &format!("sfx[{i}].t"),
        )?;
        if at_out > duration + 1e-6 {
            return Err(Error::with_fix(
                format!("sfx[{i}].t lands at {at_out:.2}s, past the end ({duration:.2}s)"),
                "move the sfx earlier, or lengthen the timeline",
            ));
        }
        sfx.push(PlannedSfx {
            at_out,
            file: effect.file.clone(),
            gain_db: effect.gain_db,
        });
    }

    Ok(Plan {
        slug: demo.slug.clone(),
        width: demo.output.width,
        height: demo.output.height,
        fps: demo.output.fps,
        source: demo.source.clone(),
        duration,
        frames: (duration * fps).round().max(1.0) as u64,
        segments,
        sfx,
        music: music_cfg.map(|music| PlannedMusic {
            file: music.file.clone(),
            start: music_start,
            offset: music.offset,
            gain_db: music.gain_db,
            fade_out: music.fade_out,
        }),
        camera_keys,
        snap_on_cut: demo.camera.snap_on_cut,
        masks,
        end_card,
        warnings,
    })
}

fn beat_output_time(
    index: u32,
    ctx: &Ctx<'_>,
    offset: f64,
    music_start: f64,
    label: &str,
) -> Result<f64> {
    let beats = ctx.beats.ok_or_else(|| {
        Error::with_fix(
            format!("{label}: beat:{index} referenced but no beats are loaded"),
            "run `splice beats <audio>` and set \"beats\" in demo.json, or use seconds",
        )
    })?;
    let beat = beats.beat(index).ok_or_else(|| {
        Error::with_fix(
            format!(
                "{label}: beat:{index} is not in beats.json ({} beats)",
                beats.beats.len()
            ),
            "pick an existing index, e.g. from the beats file",
        )
    })?;
    let t = music_start + beat.t - offset;
    if t < 0.0 {
        return Err(Error::with_fix(
            format!("{label}: beat:{index} lands at {t:.2}s, before the timeline starts"),
            "lower \"music.offset\" or raise \"music.start\"",
        ));
    }
    Ok(t)
}

fn resolve_output_time(
    reference: &Ref,
    ctx: &Ctx<'_>,
    offset: f64,
    music_start: f64,
    segments: &[PlannedSegment],
    label: &str,
) -> Result<f64> {
    match reference {
        Ref::Seconds(t) => {
            if !t.is_finite() || *t < 0.0 {
                return Err(Error::with_fix(
                    format!("{label}: time must be a non-negative number"),
                    "check demo.json",
                ));
            }
            Ok(*t)
        }
        Ref::Beat(index) => beat_output_time(*index, ctx, offset, music_start, label),
        Ref::Action(key) => {
            let actions = ctx.actions.ok_or_else(|| {
                Error::with_fix(
                    format!("{label}: action ref \"{key}\" needs an actions log"),
                    "set \"actions\" in demo.json, or use seconds/beats",
                )
            })?;
            let action = find_action(actions, key).ok_or_else(|| {
                Error::with_fix(
                    format!(
                        "{label}: no action matches \"{key}\" ({} actions logged)",
                        actions.len()
                    ),
                    "use the action index from actions.jsonl, or its exact label",
                )
            })?;
            map_source_to_output(segments, action.t).ok_or_else(|| {
                Error::with_fix(
                    format!(
                        "{label}: action \"{key}\" at {:.2}s in the source is outside every segment",
                        action.t
                    ),
                    "extend a segment to cover that moment, or drop the ref",
                )
            })
        }
    }
}

fn find_action<'a>(actions: &'a [Action], key: &str) -> Option<&'a Action> {
    if let Ok(index) = key.parse::<usize>() {
        return actions.get(index);
    }
    actions
        .iter()
        .find(|a| a.label.as_deref() == Some(key))
        .or_else(|| {
            actions.iter().find(|a| {
                a.label
                    .as_deref()
                    .is_some_and(|label| label.eq_ignore_ascii_case(key))
            })
        })
}

fn map_source_to_output(segments: &[PlannedSegment], t: f64) -> Option<f64> {
    let segment = segments
        .iter()
        .find(|s| t + 1e-9 >= s.src_in && t < s.src_out - 1e-9)?;
    Some(if segment.reversed {
        segment.out_start + (segment.src_out - t) / segment.speed
    } else {
        segment.out_start + (t - segment.src_in) / segment.speed
    })
}
