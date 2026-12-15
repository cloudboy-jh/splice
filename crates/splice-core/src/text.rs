use std::path::{Path, PathBuf};

use ab_glyph::{point, Font, FontArc, PxScale, ScaleFont};
use tiny_skia::Pixmap;

use crate::error::{Error, Result};

/// Premultiplied RGBA text bitmap.
pub struct TextRaster {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

pub struct TextRenderer {
    font: FontArc,
}

impl TextRenderer {
    pub fn load(preferred: Option<&Path>) -> Result<Self> {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(path) = preferred {
            candidates.push(path.to_path_buf());
        }
        if let Some(env) = std::env::var_os("SPLICE_FONT") {
            candidates.push(PathBuf::from(env));
        }
        candidates.push(PathBuf::from("C:/Windows/Fonts/segoeuib.ttf"));
        candidates.push(PathBuf::from("C:/Windows/Fonts/segoeui.ttf"));
        candidates.push(PathBuf::from(
            "/System/Library/Fonts/Supplemental/Arial.ttf",
        ));
        candidates.push(PathBuf::from("/System/Library/Fonts/Helvetica.ttf"));
        candidates.push(PathBuf::from(
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ));

        for candidate in candidates {
            if candidate.exists() {
                let bytes = std::fs::read(&candidate).map_err(|e| {
                    Error::with_fix(
                        format!("cannot read font {}: {e}", candidate.display()),
                        "point SPLICE_FONT at a .ttf file",
                    )
                })?;
                let font = FontArc::try_from_vec(bytes).map_err(|_| {
                    Error::with_fix(
                        format!("{} is not a usable TrueType font", candidate.display()),
                        "set SPLICE_FONT to a .ttf file",
                    )
                })?;
                return Ok(Self { font });
            }
        }
        Err(Error::with_fix(
            "no usable font found".to_string(),
            "set SPLICE_FONT to a .ttf file (e.g. Segoe UI or Inter)",
        ))
    }

    pub fn raster(&self, text: &str, px: f32, color: [u8; 4]) -> Result<TextRaster> {
        let scaled = self.font.as_scaled(PxScale::from(px));
        let ascent = scaled.ascent();
        let descent = scaled.descent();
        let line_h = (ascent - descent).ceil().max(px);
        let advance: f32 = text
            .chars()
            .map(|c| scaled.h_advance(scaled.glyph_id(c)))
            .sum();
        let pad = 2.0f32;
        let width = (advance.ceil() + pad * 2.0).max(1.0) as u32;
        let height = (line_h + pad * 2.0).max(1.0) as u32;
        let mut coverage = vec![0f32; (width * height) as usize];

        let mut caret = pad;
        for ch in text.chars() {
            let id = scaled.glyph_id(ch);
            let glyph = id.with_scale_and_position(PxScale::from(px), point(caret, pad + ascent));
            if let Some(outlined) = self.font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                outlined.draw(|gx, gy, cov| {
                    let x = bounds.min.x as i32 + gx as i32;
                    let y = bounds.min.y as i32 + gy as i32;
                    if x >= 0 && y >= 0 && (x as u32) < width && (y as u32) < height {
                        let index = y as usize * width as usize + x as usize;
                        if cov > coverage[index] {
                            coverage[index] = cov;
                        }
                    }
                });
            }
            caret += scaled.h_advance(id);
        }

        let mut data = vec![0u8; (width * height * 4) as usize];
        let (r, g, b, a) = (
            color[0] as f32,
            color[1] as f32,
            color[2] as f32,
            color[3] as f32,
        );
        for (i, cov) in coverage.iter().enumerate() {
            if *cov > 0.0 {
                let alpha = cov * a;
                data[i * 4] = (r * alpha / 255.0) as u8;
                data[i * 4 + 1] = (g * alpha / 255.0) as u8;
                data[i * 4 + 2] = (b * alpha / 255.0) as u8;
                data[i * 4 + 3] = alpha as u8;
            }
        }
        Ok(TextRaster {
            width,
            height,
            data,
        })
    }
}

pub fn blit(canvas: &mut Pixmap, raster: &TextRaster, x: i32, y: i32, alpha: f32) {
    let alpha = alpha.clamp(0.0, 1.0);
    if alpha <= 0.0 {
        return;
    }
    let cw = canvas.width() as i32;
    let ch = canvas.height() as i32;
    let dst = canvas.data_mut();
    for row in 0..raster.height as i32 {
        let ty = y + row;
        if ty < 0 || ty >= ch {
            continue;
        }
        for col in 0..raster.width as i32 {
            let tx = x + col;
            if tx < 0 || tx >= cw {
                continue;
            }
            let si = ((row as u32 * raster.width + col as u32) * 4) as usize;
            let src_a = raster.data[si + 3] as f32 * alpha;
            if src_a <= 0.0 {
                continue;
            }
            let di = ((ty * cw + tx) * 4) as usize;
            let inv = 1.0 - src_a / 255.0;
            dst[di] = (raster.data[si] as f32 + dst[di] as f32 * inv) as u8;
            dst[di + 1] = (raster.data[si + 1] as f32 + dst[di + 1] as f32 * inv) as u8;
            dst[di + 2] = (raster.data[si + 2] as f32 + dst[di + 2] as f32 * inv) as u8;
            dst[di + 3] = 255;
        }
    }
}
