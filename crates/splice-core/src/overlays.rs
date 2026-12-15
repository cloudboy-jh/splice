use std::collections::HashMap;

use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

use crate::error::{Error, Result};

#[derive(Debug, Clone)]
pub struct Style {
    pub bg: [u8; 3],
    pub card_radius: f32,
    pub caption_px: f32,
    pub caption_margin: f32,
    pub ring_px: f32,
}

pub fn style(theme: &Option<String>, out_h: u32) -> Style {
    let caption_px = (out_h as f32 * 0.042).max(14.0);
    let mut style = Style {
        bg: [9, 10, 12],
        card_radius: out_h as f32 * 0.026,
        caption_px,
        caption_margin: out_h as f32 * 0.065,
        ring_px: out_h as f32 * 0.018,
    };
    if theme.as_deref() == Some("compi") {
        style.bg = [7, 7, 9];
        style.card_radius = out_h as f32 * 0.03;
    }
    style
}

pub fn parse_color(text: &str) -> [u8; 4] {
    let hex = text.trim_start_matches('#');
    let channel = |i: usize| -> u8 {
        hex.get(i..i + 2)
            .and_then(|s| u8::from_str_radix(s, 16).ok())
            .unwrap_or(0)
    };
    match hex.len() {
        6 => [channel(0), channel(2), channel(4), 255],
        8 => [channel(0), channel(2), channel(4), channel(6)],
        _ => [0, 0, 0, 255],
    }
}

pub fn background(canvas: &mut Pixmap, rgb: [u8; 3]) {
    canvas.fill(Color::from_rgba8(rgb[0], rgb[1], rgb[2], 255));
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let mut pb = PathBuilder::new();
    if r <= 0.5 {
        pb.push_rect(Rect::from_xywh(x, y, w, h)?);
    } else {
        let (l, t, right, bottom) = (x, y, x + w, y + h);
        pb.move_to(l + r, t);
        pb.line_to(right - r, t);
        pb.quad_to(right, t, right, t + r);
        pb.line_to(right, bottom - r);
        pb.quad_to(right, bottom, right - r, bottom);
        pb.line_to(l + r, bottom);
        pb.quad_to(l, bottom, l, bottom - r);
        pb.line_to(l, t + r);
        pb.quad_to(l, t, l + r, t);
        pb.close();
    }
    pb.finish()
}

/// Alpha mask (premultiplied white) for a rounded card of the given size.
pub fn rounded_mask(w: u32, h: u32, radius: f32) -> Result<Pixmap> {
    let mut mask = Pixmap::new(w, h)
        .ok_or_else(|| Error::new(format!("cannot allocate {w}x{h} card mask")))?;
    let path = rounded_rect_path(0.0, 0.0, w as f32, h as f32, radius)
        .ok_or_else(|| Error::new("invalid card rectangle"))?;
    let mut paint = Paint::default();
    paint.set_color(Color::WHITE);
    paint.anti_alias = true;
    mask.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    Ok(mask)
}

/// Soft shadow under a card: a few stacked translucent rounded rects.
pub fn draw_shadow(canvas: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, radius: f32) {
    for (i, alpha) in [(10.0f32, 26u8), (20.0, 18), (30.0, 12)] {
        if let Some(path) = rounded_rect_path(
            x - i,
            y - i * 0.4 + 6.0,
            w + i * 2.0,
            h + i * 2.0,
            radius + i,
        ) {
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba8(0, 0, 0, alpha));
            paint.anti_alias = true;
            canvas.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }
}

pub fn draw_rect(canvas: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, rgba: [u8; 4]) {
    let Some(rect) = Rect::from_xywh(x, y, w, h) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]));
    canvas.fill_rect(rect, &paint, Transform::identity(), None);
}

pub fn draw_ring(canvas: &mut Pixmap, cx: f32, cy: f32, radius: f32, alpha: u8) {
    let Some(path) = PathBuilder::from_circle(cx, cy, radius) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba8(255, 255, 255, alpha));
    paint.anti_alias = true;
    let stroke = Stroke {
        width: (radius * 0.12).max(1.5),
        ..Default::default()
    };
    canvas.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

/// Scales an opaque RGBA buffer into the card's rounded rect, compositing
/// over whatever is already on the canvas.
pub fn composite_card(
    canvas: &mut Pixmap,
    video: &[u8],
    video_w: u32,
    video_h: u32,
    mask: &Pixmap,
    offset_x: u32,
    offset_y: u32,
) {
    let cw = canvas.width();
    let ch = canvas.height();
    let dst = canvas.data_mut();
    let mask_data = mask.data();
    for row in 0..video_h {
        let ty = offset_y + row;
        if ty >= ch {
            break;
        }
        for col in 0..video_w {
            let tx = offset_x + col;
            if tx >= cw {
                break;
            }
            let mi = ((row * video_w + col) * 4) as usize;
            let a = mask_data[mi + 3] as u32;
            if a == 0 {
                continue;
            }
            let vi = ((row * video_w + col) * 4) as usize;
            let di = ((ty * cw + tx) * 4) as usize;
            if a == 255 {
                dst[di] = video[vi];
                dst[di + 1] = video[vi + 1];
                dst[di + 2] = video[vi + 2];
                dst[di + 3] = 255;
            } else {
                let inv = 255 - a;
                dst[di] = ((video[vi] as u32 * a + dst[di] as u32 * inv) / 255) as u8;
                dst[di + 1] = ((video[vi + 1] as u32 * a + dst[di + 1] as u32 * inv) / 255) as u8;
                dst[di + 2] = ((video[vi + 2] as u32 * a + dst[di + 2] as u32 * inv) / 255) as u8;
                dst[di + 3] = 255;
            }
        }
    }
}

/// Copies an opaque RGBA buffer over the whole canvas.
pub fn copy_opaque(canvas: &mut Pixmap, video: &[u8]) {
    canvas.data_mut().copy_from_slice(video);
}

/// Separable box blur on RGBA data (used for the end-card backdrop).
pub fn blur(data: &mut [u8], width: u32, height: u32, radius: u32) {
    if radius == 0 || width == 0 || height == 0 {
        return;
    }
    let w = width as usize;
    let h = height as usize;
    let r = radius as isize;
    let mut temp = data.to_vec();
    let pass = |src: &[u8], dst: &mut [u8], horizontal: bool| {
        let outer = if horizontal { h } else { w };
        let inner = if horizontal { w } else { h };
        for o in 0..outer {
            for i in 0..inner {
                let mut sum = [0u32; 4];
                let mut count = 0u32;
                for k in -r..=r {
                    let j = i as isize + k;
                    if j < 0 || j >= inner as isize {
                        continue;
                    }
                    let idx = if horizontal {
                        (o * w + j as usize) * 4
                    } else {
                        (j as usize * w + o) * 4
                    };
                    for c in 0..4 {
                        sum[c] += src[idx + c] as u32;
                    }
                    count += 1;
                }
                let odx = if horizontal {
                    (o * w + i) * 4
                } else {
                    (i * w + o) * 4
                };
                for c in 0..4 {
                    dst[odx + c] = (sum[c] / count.max(1)) as u8;
                }
            }
        }
    };
    pass(data, &mut temp, true);
    pass(&temp, data, false);
}

pub struct MaskCache {
    masks: HashMap<(u32, u32, u32), Pixmap>,
}

impl MaskCache {
    pub fn new() -> Self {
        Self {
            masks: HashMap::new(),
        }
    }

    pub fn get(&mut self, w: u32, h: u32, radius: f32) -> Result<&Pixmap> {
        let key = (w, h, radius.round() as u32);
        if !self.masks.contains_key(&key) {
            let mask = rounded_mask(w, h, radius)?;
            self.masks.insert(key, mask);
        }
        Ok(self.masks.get(&key).expect("mask inserted"))
    }
}

impl Default for MaskCache {
    fn default() -> Self {
        Self::new()
    }
}

pub fn draw_round_rect(
    canvas: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    rgba: [u8; 4],
) {
    let Some(path) = rounded_rect_path(x, y, w, h, radius) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]));
    paint.anti_alias = true;
    canvas.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
}
