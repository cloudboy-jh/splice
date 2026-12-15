use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use fast_image_resize::images::Image;
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use tiny_skia::{IntSize, Pixmap};

use crate::actions::Action;
use crate::camera::{Camera, Crop};
use crate::config::Demo;
use crate::error::{Error, Result};
use crate::frames::{grab, Decoder, Encoder};
use crate::overlays::{self, MaskCache, Style};
use crate::text::{self, TextRaster, TextRenderer};
use crate::timeline::{Plan, PlannedSegment};

#[derive(Debug, Clone, Copy)]
struct CamTarget {
    scale: f64,
    x: Option<f64>,
    y: Option<f64>,
}

#[derive(Debug, Clone, Copy)]
struct Geom {
    inner_w: u32,
    inner_h: u32,
    offset_x: u32,
    offset_y: u32,
    crop: Crop,
}

struct SegDecoder {
    seg: usize,
    decoder: Decoder,
    count: i64,
    buf: Vec<u8>,
}

pub struct Renderer<'a> {
    plan: &'a Plan,
    source: PathBuf,
    src_w: u32,
    src_h: u32,
    src_fps: f64,
    pub out_w: u32,
    pub out_h: u32,
    pub fps: f64,
    camera: Camera,
    tracks: Vec<(f64, CamTarget)>,
    canvas: Pixmap,
    masks: MaskCache,
    resizer: Resizer,
    dests: HashMap<(u32, u32), Image<'static>>,
    rgba: Vec<u8>,
    frame: Vec<u8>,
    text: TextRenderer,
    style: Style,
    captions: HashMap<(String, u32), TextRaster>,
    actions: Option<&'a [Action]>,
    decoder: Option<SegDecoder>,
    cam_time: f64,
    last_seg: Option<usize>,
    geom: Option<Geom>,
    body_snapshot: Option<Vec<u8>>,
    card_backdrop: Option<Vec<u8>>,
    logo: Option<Pixmap>,
    end_title: Option<TextRaster>,
    end_subtitle: Option<TextRaster>,
}

impl<'a> Renderer<'a> {
    pub fn new(
        dir: &Path,
        demo: &'a Demo,
        plan: &'a Plan,
        actions: Option<&'a [Action]>,
        draft: bool,
    ) -> Result<Self> {
        let source = dir.join(&demo.source);
        let media = crate::probe::probe(&source)?;
        if media.width == 0 || media.height == 0 {
            return Err(Error::with_fix(
                format!("{} reports no frame size", source.display()),
                "re-export the take as an H.264 MP4",
            ));
        }
        let src_fps = media.fps.unwrap_or(60.0);
        if !(1.0..=240.0).contains(&src_fps) {
            return Err(Error::with_fix(
                format!("source frame rate {src_fps:.2} is unusable"),
                "re-encode the take at a constant frame rate",
            ));
        }
        let (out_w, out_h) = if draft {
            ((plan.width / 2) & !1, (plan.height / 2) & !1)
        } else {
            (plan.width, plan.height)
        };
        let out_w = out_w.max(2);
        let out_h = out_h.max(2);
        let fps = if draft {
            ((plan.fps / 2).max(15)) as f64
        } else {
            plan.fps as f64
        };

        let mut tracks: Vec<(f64, CamTarget)> = plan
            .camera_keys
            .iter()
            .map(|key| {
                (
                    key.at_out,
                    CamTarget {
                        scale: key.scale,
                        x: key.x,
                        y: key.y,
                    },
                )
            })
            .collect();
        for segment in &plan.segments {
            if let Some(zoom) = &segment.zoom {
                tracks.push((
                    zoom.at_out,
                    CamTarget {
                        scale: zoom.scale,
                        x: zoom.x,
                        y: zoom.y,
                    },
                ));
            }
        }
        tracks.sort_by(|a, b| a.0.total_cmp(&b.0));

        let canvas = Pixmap::new(out_w, out_h)
            .ok_or_else(|| Error::new(format!("cannot allocate a {out_w}x{out_h} canvas")))?;
        let style = overlays::style(&demo.theme, out_h);
        let logo = match &plan.end_card {
            Some(card) => match &card.logo {
                Some(rel) => {
                    let path = dir.join(rel);
                    if path.exists() {
                        Some(load_logo(&path, (out_h as f32 * 0.16) as u32)?)
                    } else {
                        None
                    }
                }
                None => None,
            },
            None => None,
        };

        let mut renderer = Self {
            plan,
            source,
            src_w: media.width,
            src_h: media.height,
            src_fps,
            out_w,
            out_h,
            fps,
            camera: Camera::new(media.width, media.height, &demo.camera),
            tracks,
            canvas,
            masks: MaskCache::new(),
            resizer: Resizer::new(),
            dests: HashMap::new(),
            rgba: Vec::new(),
            frame: Vec::new(),
            text: TextRenderer::load(None)?,
            style,
            captions: HashMap::new(),
            actions,
            decoder: None,
            cam_time: 0.0,
            last_seg: None,
            geom: None,
            body_snapshot: None,
            card_backdrop: None,
            logo,
            end_title: None,
            end_subtitle: None,
        };

        if let Some(card) = &plan.end_card {
            let title_px = out_h as f32 * 0.085;
            renderer.end_title = Some(renderer.text.raster(
                &card.title,
                title_px,
                [255, 255, 255, 255],
            )?);
            if let Some(subtitle) = &card.subtitle {
                renderer.end_subtitle = Some(renderer.text.raster(
                    subtitle,
                    out_h as f32 * 0.034,
                    [255, 255, 255, 210],
                )?);
            }
        }
        Ok(renderer)
    }

    pub fn canvas(&self) -> &Pixmap {
        &self.canvas
    }

    pub fn body_end(&self) -> f64 {
        self.plan.segments.last().map(|s| s.out_end).unwrap_or(0.0)
    }

    pub fn render_frame(&mut self, t_out: f64, sequential: bool) -> Result<()> {
        let body_end = self.body_end();
        if t_out >= body_end {
            return self.render_end_card(t_out - body_end);
        }
        let seg_idx = self.segment_index(t_out);
        if self.last_seg != Some(seg_idx) {
            if self.plan.snap_on_cut && self.last_seg.is_some() {
                let target = self.target_at(t_out);
                self.camera.snap(target.scale, target.x, target.y);
                self.cam_time = t_out;
            }
            self.last_seg = Some(seg_idx);
        }
        self.sync_camera(t_out);
        self.compose_body(seg_idx, t_out, sequential)?;
        self.draw_overlays(seg_idx, t_out)?;
        if t_out >= body_end - 1.5 / self.fps {
            self.body_snapshot = Some(self.canvas.data().to_vec());
        }
        Ok(())
    }

    fn segment_index(&self, t: f64) -> usize {
        self.plan
            .segments
            .iter()
            .position(|s| t < s.out_end - 1e-9)
            .unwrap_or(self.plan.segments.len().saturating_sub(1))
    }

    fn target_at(&self, t: f64) -> CamTarget {
        let mut target = CamTarget {
            scale: 1.0,
            x: None,
            y: None,
        };
        for (at, value) in &self.tracks {
            if *at <= t + 1e-9 {
                target = *value;
            } else {
                break;
            }
        }
        target
    }

    fn sync_camera(&mut self, t_out: f64) {
        let mut guard = 0u32;
        while self.cam_time < t_out - 1e-9 && guard < 1_000_000 {
            let step = (1.0 / self.fps).min(t_out - self.cam_time).max(1e-6);
            let target = self.target_at(self.cam_time + step);
            self.camera.advance(step, target.scale, target.x, target.y);
            self.cam_time += step;
            guard += 1;
        }
    }

    fn compose_body(&mut self, seg_idx: usize, t_out: f64, sequential: bool) -> Result<()> {
        let seg = self.plan.segments[seg_idx].clone();
        let local = (t_out - seg.out_start).max(0.0);
        let half = 0.5 / self.src_fps;
        let hi = (seg.src_out - half).max(seg.src_in);
        let lo = seg.src_in.min(hi);
        let src_t = if seg.reversed {
            (seg.src_out - local * seg.speed).clamp(lo, hi)
        } else {
            (seg.src_in + local * seg.speed).clamp(lo, hi)
        };
        self.read_frame(seg_idx, &seg, src_t, t_out, sequential)?;

        let (inner_w, inner_h, offset_x, offset_y) = match seg.card {
            Some(card) => {
                let w = ((self.out_w as f64 * card).round() as u32).max(2) & !1;
                let h = ((self.out_h as f64 * card).round() as u32).max(2) & !1;
                (w, h, (self.out_w - w) / 2, (self.out_h - h) / 2)
            }
            None => (self.out_w, self.out_h, 0, 0),
        };

        let crop = self.camera.crop(inner_w, inner_h);
        self.resize_frame(crop, inner_w, inner_h)?;
        self.geom = Some(Geom {
            inner_w,
            inner_h,
            offset_x,
            offset_y,
            crop,
        });

        match seg.card {
            Some(_) => {
                overlays::background(&mut self.canvas, self.style.bg);
                overlays::draw_shadow(
                    &mut self.canvas,
                    offset_x as f32 - 6.0,
                    offset_y as f32 - 2.0,
                    inner_w as f32 + 12.0,
                    inner_h as f32 + 12.0,
                    self.style.card_radius,
                );
                let mask = self.masks.get(inner_w, inner_h, self.style.card_radius)?;
                overlays::composite_card(
                    &mut self.canvas,
                    &self.rgba,
                    inner_w,
                    inner_h,
                    mask,
                    offset_x,
                    offset_y,
                );
            }
            None => {
                overlays::copy_opaque(&mut self.canvas, &self.rgba);
            }
        }
        Ok(())
    }

    fn read_frame(
        &mut self,
        seg_idx: usize,
        seg: &PlannedSegment,
        src_t: f64,
        t_out: f64,
        sequential: bool,
    ) -> Result<()> {
        if !sequential || seg.reversed {
            self.frame = grab(&self.source, src_t, self.src_w, self.src_h)?;
            return Ok(());
        }
        let rebuild = self
            .decoder
            .as_ref()
            .map(|d| d.seg != seg_idx)
            .unwrap_or(true);
        if rebuild {
            self.decoder = Some(SegDecoder {
                seg: seg_idx,
                decoder: Decoder::open(
                    &self.source,
                    seg.src_in,
                    (seg.src_out - seg.src_in).max(0.05),
                    self.src_fps,
                    self.src_w,
                    self.src_h,
                )?,
                count: 0,
                buf: Vec::new(),
            });
        }
        let want = (((t_out - seg.out_start) * seg.speed) * self.src_fps).floor() as i64;
        let want = want.max(0);
        let decoder = self.decoder.as_mut().expect("decoder created above");
        while decoder.count <= want {
            if !decoder.decoder.read(&mut decoder.buf)? {
                break;
            }
            decoder.count += 1;
        }
        self.frame.clear();
        self.frame.extend_from_slice(&decoder.buf);
        Ok(())
    }

    fn resize_frame(&mut self, crop: Crop, dst_w: u32, dst_h: u32) -> Result<()> {
        let src_image =
            Image::from_slice_u8(self.src_w, self.src_h, &mut self.frame, PixelType::U8x3)
                .map_err(|e| Error::new(format!("bad source frame buffer: {e:?}")))?;
        let dst = self
            .dests
            .entry((dst_w, dst_h))
            .or_insert_with(|| Image::new(dst_w, dst_h, PixelType::U8x3));
        let options = ResizeOptions::new()
            .resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3))
            .crop(crop.left, crop.top, crop.width, crop.height);
        self.resizer
            .resize(&src_image, dst, &options)
            .map_err(|e| Error::new(format!("resize failed: {e:?}")))?;
        let src = dst.buffer();
        let need = (dst_w * dst_h * 4) as usize;
        if self.rgba.len() != need {
            self.rgba.resize(need, 255);
        }
        for p in 0..(dst_w * dst_h) as usize {
            let s = p * 3;
            let d = p * 4;
            self.rgba[d] = src[s + 2];
            self.rgba[d + 1] = src[s + 1];
            self.rgba[d + 2] = src[s];
            self.rgba[d + 3] = 255;
        }
        Ok(())
    }

    fn draw_overlays(&mut self, seg_idx: usize, t_out: f64) -> Result<()> {
        let seg = self.plan.segments[seg_idx].clone();
        let Some(geom) = self.geom else {
            return Ok(());
        };
        let kx = geom.inner_w as f64 / geom.crop.width;
        let ky = geom.inner_h as f64 / geom.crop.height;
        let to_x = |x: f64| ((x - geom.crop.left) * kx + geom.offset_x as f64) as f32;
        let to_y = |y: f64| ((y - geom.crop.top) * ky + geom.offset_y as f64) as f32;

        for mask in &self.plan.masks {
            if t_out + 1e-9 < mask.out_start || t_out >= mask.out_end - 1e-9 {
                continue;
            }
            let color = overlays::parse_color(&mask.color);
            overlays::draw_rect(
                &mut self.canvas,
                to_x(mask.x),
                to_y(mask.y),
                (mask.w * kx) as f32,
                (mask.h * ky) as f32,
                color,
            );
        }

        if seg.cursor_trail {
            if let Some(actions) = self.actions {
                for action in actions {
                    if action.kind != "click"
                        || action.t + 1e-9 < seg.src_in
                        || action.t >= seg.src_out
                    {
                        continue;
                    }
                    let (Some(x), Some(y)) = (action.x, action.y) else {
                        continue;
                    };
                    let local_in_seg = if seg.reversed {
                        (seg.src_out - action.t) / seg.speed
                    } else {
                        (action.t - seg.src_in) / seg.speed
                    };
                    let at = seg.out_start + local_in_seg;
                    let age = t_out - at;
                    if !(0.0..0.6).contains(&age) {
                        continue;
                    }
                    let alpha = ((1.0 - age / 0.6) * 200.0) as u8;
                    overlays::draw_ring(
                        &mut self.canvas,
                        to_x(x),
                        to_y(y),
                        self.style.ring_px,
                        alpha,
                    );
                }
            }
        }

        if let Some(caption) = &seg.caption {
            let duration = seg.out_end - seg.out_start;
            let local = (t_out - seg.out_start).max(0.0);
            let alpha = if local < 0.25 {
                (local / 0.25) as f32
            } else if duration - local < 0.25 {
                ((duration - local) / 0.25).max(0.0) as f32
            } else {
                1.0
            };
            if alpha > 0.0 {
                let key = (caption.clone(), self.style.caption_px as u32);
                if !self.captions.contains_key(&key) {
                    let raster =
                        self.text
                            .raster(caption, self.style.caption_px, [255, 255, 255, 255])?;
                    self.captions.insert(key.clone(), raster);
                }
                let raster = self.captions.get(&key).expect("caption inserted");
                let x = ((self.out_w as i32 - raster.width as i32) / 2).max(0);
                let y =
                    (self.out_h as i32 - self.style.caption_margin as i32 - raster.height as i32)
                        .max(0);
                let slide = ((1.0 - alpha) * 10.0) as i32;
                overlays::draw_round_rect(
                    &mut self.canvas,
                    x as f32 - 22.0,
                    (y + slide) as f32 - 12.0,
                    raster.width as f32 + 44.0,
                    raster.height as f32 + 24.0,
                    16.0,
                    [0, 0, 0, (110.0 * alpha) as u8],
                );
                text::blit(&mut self.canvas, raster, x, y + slide, alpha);
            }
        }
        Ok(())
    }

    fn render_end_card(&mut self, local: f64) -> Result<()> {
        let Some(card) = self.plan.end_card.clone() else {
            return Ok(());
        };
        if self.card_backdrop.is_none() {
            if self.body_snapshot.is_none() {
                let body_end = self.body_end();
                let t = (body_end - 0.05).max(0.0);
                let seg_idx = self.segment_index(t);
                self.compose_body(seg_idx, t, false)?;
                self.body_snapshot = Some(self.canvas.data().to_vec());
            }
            let mut data = self.body_snapshot.clone().expect("snapshot set above");
            if card.bg_blur {
                overlays::blur(&mut data, self.out_w, self.out_h, (self.out_h / 22).max(4));
                for pixel in data.chunks_exact_mut(4) {
                    pixel[0] = (pixel[0] as u32 * 130 / 255) as u8;
                    pixel[1] = (pixel[1] as u32 * 130 / 255) as u8;
                    pixel[2] = (pixel[2] as u32 * 130 / 255) as u8;
                }
            }
            self.card_backdrop = Some(data);
        }
        self.canvas
            .data_mut()
            .copy_from_slice(self.card_backdrop.as_ref().expect("backdrop set"));

        let alpha = (local / 0.35).clamp(0.0, 1.0) as f32;
        if let Some(logo) = &self.logo {
            let x = (self.out_w as i32 - logo.width() as i32) / 2;
            let y = (self.out_h as f32 * 0.30) as i32;
            draw_image(&mut self.canvas, logo, x, y, alpha);
        }
        if let Some(title) = &self.end_title {
            let x = (self.out_w as i32 - title.width as i32) / 2;
            let y = (self.out_h as f32 * 0.52) as i32;
            text::blit(&mut self.canvas, title, x, y, alpha);
        }
        if let Some(subtitle) = &self.end_subtitle {
            let x = (self.out_w as i32 - subtitle.width as i32) / 2;
            let y = (self.out_h as f32 * 0.62) as i32;
            text::blit(&mut self.canvas, subtitle, x, y, alpha * 0.9);
        }
        Ok(())
    }
}

fn load_logo(path: &Path, target_h: u32) -> Result<Pixmap> {
    let image = image::open(path)
        .map_err(|e| {
            Error::with_fix(
                format!("cannot read logo {}: {e}", path.display()),
                "use a PNG with transparency",
            )
        })?
        .to_rgba8();
    let (w, h) = image.dimensions();
    if h == 0 {
        return Err(Error::new("logo has zero height"));
    }
    let scale = target_h as f32 / h as f32;
    let nw = ((w as f32 * scale).round() as u32).max(1);
    let resized =
        image::imageops::resize(&image, nw, target_h, image::imageops::FilterType::Triangle);
    let mut data = resized.into_raw();
    for pixel in data.chunks_exact_mut(4) {
        let a = pixel[3] as u32;
        pixel[0] = (pixel[0] as u32 * a / 255) as u8;
        pixel[1] = (pixel[1] as u32 * a / 255) as u8;
        pixel[2] = (pixel[2] as u32 * a / 255) as u8;
    }
    Pixmap::from_vec(
        data,
        IntSize::from_wh(nw, target_h).ok_or_else(|| Error::new("bad logo size"))?,
    )
    .ok_or_else(|| Error::new("cannot allocate logo pixmap"))
}

fn draw_image(canvas: &mut Pixmap, image: &Pixmap, x: i32, y: i32, alpha: f32) {
    let cw = canvas.width() as i32;
    let ch = canvas.height() as i32;
    let dst = canvas.data_mut();
    let src = image.data();
    for row in 0..image.height() as i32 {
        let ty = y + row;
        if ty < 0 || ty >= ch {
            continue;
        }
        for col in 0..image.width() as i32 {
            let tx = x + col;
            if tx < 0 || tx >= cw {
                continue;
            }
            let si = ((row as u32 * image.width() + col as u32) * 4) as usize;
            let a = src[si + 3] as f32 * alpha;
            if a <= 0.0 {
                continue;
            }
            let di = ((ty * cw + tx) * 4) as usize;
            let inv = 1.0 - a / 255.0;
            dst[di] = (src[si] as f32 * alpha + dst[di] as f32 * inv) as u8;
            dst[di + 1] = (src[si + 1] as f32 * alpha + dst[di + 1] as f32 * inv) as u8;
            dst[di + 2] = (src[si + 2] as f32 * alpha + dst[di + 2] as f32 * inv) as u8;
            dst[di + 3] = 255;
        }
    }
}

#[derive(Debug, Clone)]
pub struct Stats {
    pub frames: u64,
    pub elapsed: f64,
    pub bytes: u64,
    pub path: PathBuf,
}

pub fn render(
    dir: &Path,
    demo: &Demo,
    plan: &Plan,
    actions: Option<&[Action]>,
    out: &Path,
    draft: bool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Stats> {
    let mut renderer = Renderer::new(dir, demo, plan, actions, draft)?;
    let fps = renderer.fps;
    let frames = ((plan.duration * fps).round() as u64).max(1);
    let tmp = out.with_file_name(format!(".{}.video.mp4", plan.slug));
    let (preset, crf) = if draft {
        ("ultrafast", 23)
    } else {
        ("slow", 17)
    };
    let mut encoder = Encoder::open(&tmp, renderer.out_w, renderer.out_h, fps, preset, crf)?;
    let start = Instant::now();
    for i in 0..frames {
        let t = i as f64 / fps;
        renderer.render_frame(t, true)?;
        encoder.write(renderer.canvas().data())?;
        if i % 30 == 0 {
            progress(i, frames);
        }
    }
    encoder.finish()?;
    progress(frames, frames);

    let has_audio = plan.music.is_some() || !plan.sfx.is_empty();
    if has_audio {
        crate::audio::mix(out, Some(&tmp), plan, dir, false)?;
        let _ = std::fs::remove_file(&tmp);
    } else {
        std::fs::rename(&tmp, out)
            .or_else(|_| {
                std::fs::copy(&tmp, out).map(|_| {
                    let _ = std::fs::remove_file(&tmp);
                })
            })
            .map_err(|e| Error::new(format!("cannot write {}: {e}", out.display())))?;
    }

    let bytes = std::fs::metadata(out).map(|m| m.len()).unwrap_or(0);
    Ok(Stats {
        frames,
        elapsed: start.elapsed().as_secs_f64(),
        bytes,
        path: out.to_path_buf(),
    })
}

pub fn still(
    dir: &Path,
    demo: &Demo,
    plan: &Plan,
    actions: Option<&[Action]>,
    t: f64,
    draft: bool,
    out: &Path,
) -> Result<()> {
    let mut renderer = Renderer::new(dir, demo, plan, actions, draft)?;
    renderer.render_frame(t, false)?;
    save_png(renderer.canvas(), out)
}

pub fn strip(
    dir: &Path,
    demo: &Demo,
    plan: &Plan,
    actions: Option<&[Action]>,
    times: &[f64],
    draft: bool,
    out: &Path,
) -> Result<()> {
    if times.is_empty() {
        return Err(Error::with_fix(
            "no timestamps".to_string(),
            "pass --at 0,3,6",
        ));
    }
    let mut renderer = Renderer::new(dir, demo, plan, actions, draft)?;
    let mut tiles = Vec::with_capacity(times.len());
    for t in times {
        renderer.render_frame(*t, false)?;
        tiles.push(renderer.canvas().data().to_vec());
    }
    let w = renderer.out_w;
    let h = renderer.out_h;
    let cols = if times.len() <= 2 { times.len() } else { 2 } as u32;
    let rows = (times.len() as u32).div_ceil(cols);
    let gap = (w / 200).max(4);
    let tile_w = (w / cols) & !1;
    let tile_h = ((tile_w as f64 * h as f64 / w as f64).round() as u32) & !1;
    let grid_w = cols * tile_w + (cols + 1) * gap;
    let grid_h = rows * tile_h + (rows + 1) * gap;
    let style = overlays::style(&demo.theme, h);
    let mut grid = image::RgbaImage::from_pixel(
        grid_w,
        grid_h,
        image::Rgba([style.bg[0], style.bg[1], style.bg[2], 255]),
    );
    for (i, tile) in tiles.iter().enumerate() {
        let col = i as u32 % cols;
        let row = i as u32 / cols;
        let tile = image::RgbaImage::from_raw(w, h, tile.clone())
            .ok_or_else(|| Error::new("bad tile buffer"))?;
        let scaled =
            image::imageops::resize(&tile, tile_w, tile_h, image::imageops::FilterType::Triangle);
        let x = gap + col * (tile_w + gap);
        let y = gap + row * (tile_h + gap);
        image::imageops::replace(&mut grid, &scaled, x as i64, y as i64);
    }
    grid.save(out)
        .map_err(|e| Error::new(format!("cannot write {}: {e}", out.display())))
}

fn save_png(canvas: &Pixmap, out: &Path) -> Result<()> {
    image::save_buffer(
        out,
        canvas.data(),
        canvas.width(),
        canvas.height(),
        image::ColorType::Rgba8,
    )
    .map_err(|e| Error::new(format!("cannot write {}: {e}", out.display())))
}
