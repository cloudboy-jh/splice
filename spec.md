# splice — Spec

CLI tool for repeatable product demo videos: record an app, cut and zoom on music beats with Python + `ffmpeg`, and export a post-ready folder.

No React, no Remotion, no GUI timeline editor.

## Goals

- Go from a raw screen recording (or scripted take) to a polished 1080p 60fps MP4 in minutes.
- Drive edits from one small `demo.json` file that both humans and agents can read and edit cleanly.
- Fast iteration: `--draft` renders in seconds; final render produces an X/Twitter-ready H.264 MP4.
- Keep code, Python venvs, and render caches in the `splice` repo—never inside a synced cloud folder. Only finished exports land in the target post folder.

## Non-goals

- No React, Node, or browser-based rendering.
- No 3D/Blender integration (pre-rendered clips can still be spliced in as plain MP4 inputs).
- No interactive timeline GUI.
- No automatic posting to X/Twitter APIs.

## Stack

- **Rust** (workspace: `crates/splice-core`, `crates/splice-cli`)
- **`ffmpeg` + `ffprobe`** for capture, decoding, audio mixing, and H.264/AAC encoding — driven as subprocesses over rawvideo pipes, no bindings
- **`fast_image_resize`** for subpixel crop/zoom (SIMD, fractional `CropBox`), **`tiny-skia` + `cosmic-text`** for window cards, masks, captions, end cards, `stackblur` for soft blur
- **Beat detection:** `rustfft` spectral flux + onset autocorrelation; no librosa
- **CLI:** `clap`, `serde` + `serde_path_to_error` so schema errors name the field
- **Capture:** `windows-capture` + `rdev` on Windows; ScreenCaptureKit bindings on macOS
- **Optional:** `cua-driver` for scripted UI clicks/typing; `yt-dlp` when pulling reference audio from a URL

Platform order: **Windows first** (dev machine), macOS second.

---

## Workflow & CLI

```text
splice init <slug>
splice beats <audio-or-url> [--start S --duration S]
splice record --script direct.rs
splice plan [demo.json]
splice still [demo.json] --at <t> [--out f.png]
splice strip [demo.json] --at 0,3,6 [--out strip.png]
splice render [demo.json] [--draft] [--only-audio]
splice verify [demo.json]
splice export [demo.json] --to <dir>
splice doctor
```

### 1. `splice init <slug>`

Creates `demos/<slug>/` with:
- `demo.json` (starter timeline config)
- `raw/` (untracked/cached footage, `actions.jsonl`, `music.wav`, `beats.json`)
- `out/` (draft and final MP4s)

### 2. `splice beats <audio-or-url>`

- Converts input (local audio/video file, or URL via `yt-dlp`) to 48 kHz stereo `raw/music.wav`.
- Detects BPM, beat grid, and strong onset/drop peaks, writing `raw/beats.json`:

```json
{
  "bpm": 142.0,
  "duration": 32.5,
  "beats": [
    { "index": 0, "t": 0.42, "strength": 0.91, "downbeat": true },
    { "index": 1, "t": 0.84, "strength": 0.48, "downbeat": false }
  ]
}
```

- Prints a compact beat table so a human or agent can pick the exact segment and drop beats.

### 3. `splice record`

Captures a target window at **2560×1440, 60fps** (so downscaling to 1080p keeps up to 1.33× zoom razor-sharp) into `raw/video.mp4`, alongside `raw/actions.jsonl`:

```jsonl
{"t": 1.24, "type": "click", "x": 412, "y": 980, "label": "send prompt"}
{"t": 4.80, "type": "mark", "label": "split right"}
{"t": 8.15, "type": "sfx", "file": "attention.wav"}
```

One capture mode:
- **Scripted (`--script`):** runs a director script (app CLI commands, `cua-driver` clicks/typing, holds) through a small helper API and records every step into `actions.jsonl`. Runs a `cleanup` hook on exit to restore app state.

### 4. `splice render [demo.json]`

Reads `demo.json`, decodes source frames from `ffmpeg`, transforms frames in Python, and pipes raw RGB frames straight back to `ffmpeg` for H.264/AAC encoding (`yuv420p`, `+faststart`, X-compatible profile).

Capabilities:
- **Segments & speed ramps:** trim, hard cuts, speed multipliers (`0.5`, `1`, `2`, `10`), and reverse segments (for rewind reveals). Timings accept either seconds (`"t": 4.2`) or beat references (`"beat": 8`).
- **Spring camera (Cap-style):** damped spring (`stiffness`, `damping`, `mass`) moving zoom and `(x, y)` focus smoothly toward explicit coordinates or an `actions.jsonl` event. Uses subpixel `cv2.warpAffine` / bicubic sampling—no `ffmpeg zoompan` jitter. Hard cuts snap camera state immediately.
- **Window card framing:** toggle or animate between full-frame video and a padded rounded window card over a configurable background color/gradient.
- **Overlays:**
  - **Captions:** clean top/bottom text with subtle fade/slide, safe-area padding, and configurable font.
  - **Cursor trail / click rings:** optional highlight drawn from `actions.jsonl` (e.g. during a rewind).
  - **Masks:** simple colored boxes to cover sensitive UI areas (like a browser Recent list).
  - **End card:** logo/image + headline + subline, optionally over a dimmed/blurred background clip.
- **Audio mix (`ffmpeg` filtergraph):** music track aligned to the chosen start beat, plus SFX files placed at exact timestamps (or `actions.jsonl` markers), plus optional source audio with per-track gain and fade-out.
- **Draft mode (`--draft`):** renders at 720p, 30fps, `ultrafast` preset so timing and zoom tweaks take seconds.

### 5. `splice export [demo.json] --to <dir>`

Copies the final MP4 into `<dir>` (for example `Jacksmain/Compi/Twitter/0.10.2/`), optionally runs a still-capture command (e.g. `compi screenshot`), and creates a `tweets.md` template if one does not exist.

---

## `demo.json` Schema (Example)

```json
{
  "slug": "compi-0.10.2-motion",
  "output": { "width": 1920, "height": 1080, "fps": 60 },
  "source": "raw/video.mp4",
  "actions": "raw/actions.jsonl",
  "beats": "raw/beats.json",
  "music": { "file": "raw/music.wav", "offset": 12.4, "gain_db": -6, "fade_out": 1.2 },
  "camera": { "stiffness": 200, "damping": 40, "mass": 2.25 },
  "segments": [
    { "in": 0.0, "out": 4.5, "speed": 1.0, "zoom": { "scale": 1.4, "at": "action:0" }, "caption": "Every split glides into place" },
    { "in": 4.5, "out": 9.0, "speed": 1.0, "card": 0.88, "snap_end_beat": 16 },
    { "in": 9.0, "out": 0.0, "speed": 6.0, "reverse": true, "cursor_trail": true, "caption": "No one touched the mouse." }
  ],
  "sfx": [
    { "t": 3.2, "file": "assets/attention.wav", "gain_db": 0 }
  ],
  "end_card": {
    "duration": 2.5,
    "logo": "assets/eye.png",
    "title": "Compi 0.10.2",
    "subtitle": "compi.dev",
    "bg_blur": true
  }
}
```

---

## Repo Layout

```text
splice/
├── Cargo.toml
├── spec.md
├── crates/
│   ├── splice-core/
│   │   └── src/
│   │       ├── config.rs      # demo.json schema + ref grammar
│   │       ├── timeline.rs    # segments -> output-time plan
│   │       ├── probe.rs       # ffprobe: duration/size/fps
│   │       ├── beats.rs       # beats.json
│   │       ├── actions.rs     # actions.jsonl
│   │       ├── camera.rs      # spring solver + subpixel crop   (P2)
│   │       ├── overlays.rs    # card, captions, masks, end card (P3)
│   │       ├── audio.rs       # music/SFX filtergraph           (P4)
│   │       └── error.rs
│   └── splice-cli/
│       └── src/main.rs        # init, plan, doctor (P0) + the rest per phase
├── templates/
│   ├── demo.json
│   └── tweets.md
└── demos/                     # git-ignored; override with SPLICE_DEMOS
```

---

## Build Order

0. **P0 — contract:** workspace, `demo.json` schema (spec example validates verbatim), timeline compiler, `plan`, `init`, `doctor`.
1. **P1 — frames:** probe + CFR normalize, ffmpeg rawvideo pipe, `still`. Gate: ≥30 fps at 1080p on a real take.
1b. **P1b — beats:** `rustfft` onset/tempo against a one-off reference. Gate: BPM ±0.5, onsets ±10 ms.
2. **P2 — camera:** spring solver, keyframes, subpixel crop; `strip`. Gate: 30 and 60 fps trajectories match within 1 px.
3. **P3 — overlays:** window card, captions, masks, cursor trail, end card.
4. **P4 — encode:** draft mode, audio graph. Gate: 30 s final < 3 min, draft < 15 s.
5. **P5 — verify + export + presets.**
6. **P6 — record:** Windows WGC first, macOS second.

---

## Resolved decisions (2026-12)

1. **Language: Rust.** The Python plan is retired. Compi is already Rust; the renderer crates beat OpenCV/Pillow for cards and text, and subpixel crop is covered by `fast_image_resize::CropBox` (`f64` fields).
2. **Timing:** segment `in/out` are source seconds; `out: 0` = end of source; output duration is `(out-in)/speed`; `reverse` flips playback only. `snap_end_beat` forces an output boundary onto a beat and shifts the source boundary by `speed × delta`.
3. **Refs:** number or `"t:S"` = output seconds; `"beat:N"` = beats.json index mapped via `music.start - music.offset`; `"action:ID|label"` = source time mapped through the containing segment (reversed segments map from the segment end).
4. **Reverse** renders through a hash-keyed ffv1 intermediate per segment; a one-way frame pipe cannot run backwards.
5. **Agent-first CLI:** one summary line on stdout, `error:`/`fix:` on stderr, `--json` payloads, exit 0/1/2/130. No prompts, no TUI, no progress animation.
6. **No `--manual` capture.** Action logs come from the scripted director; click rings/trails use those events.
7. **Demo roots stay off the cloud folder:** `SPLICE_DEMOS` overrides the default `./demos`.

---

## Status (v0.1 implemented)

All commands in the CLI block exist: `init`, `beats`, `record`, `plan`, `still`, `strip`, `render`
(`--draft`, `--only-audio`, `--force`), `verify`, `export`, `mark`, `doctor`.

- `record` captures a client-area window with `gdigrab` at CFR 60, logs clicks (rdev) and marks, writes
  `raw/capture.meta.json`; F10 stops manually. `--script` runs a director script via `cmd /C`.
- `beats` extracts 48 kHz stereo WAV, then uses spectral flux + autocorrelation tempo + grid phase.
- `render` streams raw BGR frames from ffmpeg, resizes with subpixel `fast_image_resize` crop (Lanczos3),
  composites tiny-skia overlays, and pipes RGBA into x264 (`ultrafast` in draft, `slow` final, `+faststart`).
- Audio is muxed in a second pass: music trim/delay/gain/fade, SFX delays, `amix`, padded to the timeline.
- `strip`/`still` go through the same renderer, so framing matches the final video exactly.

## Agent surface

`splice mcp` exposes the CLI as a stdio MCP server (one JSON request per line, protocol 2024-11-05).
Tools: `init`, `beats`, `list_windows`, `record`, `plan`, `still`, `strip`, `render`, `verify`, `export`,
`mark`, `doctor`. Each tool shells out to `splice --json ...`, so the CLI contract is the only implementation
and the only thing that needs testing. `still`/`strip` return `image/png` content for the agent to inspect.
Install: `install.ps1` / `install.sh` (cargo install + doctor + config block), or `cargo install --path crates/splice-cli`.
