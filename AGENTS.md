# splice — agent notes

Rust workspace (`crates/splice-core`, `crates/splice-cli`). ffmpeg/ffprobe are the only external tools, used over pipes. No Python, no Node, no prompts, no TUI.

## Loop

1. `splice init <slug>` → `demos/<slug>/{demo.json,raw,out}`
2. `splice record --window <title substring> --demo demos/<slug>/demo.json --duration <s>`
   → `raw/video.mp4` (2560-wide cap, CFR 60), `raw/actions.jsonl`, `raw/capture.meta.json`
   - `splice record --list-windows` lists capture candidates.
   - Scripted take: `--script <cmd script>` (run through `cmd /C`); the script calls `splice mark "label"`
     (or writes the JSONL itself) and may use `cua-driver`.
3. `splice beats <audio-or-url> --demo demos/<slug>/demo.json` → `raw/music.wav`, `raw/beats.json`
4. Edit `demo.json`.
5. `splice plan demos/<slug>/demo.json` → timeline table; `--json` returns the compiled plan.
6. `splice still ... --at 3.2` → one PNG. `splice strip ... --at 0,3,6` → contact sheet.
   These are the fast visual checks; read the PNGs instead of rendering video.
7. `splice render ... --draft` → `out/draft.mp4` (half res, half fps). `splice render ...` → `out/final.mp4`.
   unchanged inputs print `up-to-date`; `--force` re-renders.
8. `splice verify` checks width/height/fps/duration/audio against the plan.
9. `splice export --to <dir>` copies `<slug>.mp4`, scaffolds `tweets.md`.

## Contract

- stdout: one summary line or a `--json` payload. stderr: `error:` then `fix:`.
- Exit 0 ok, 1 config/input, 2 ffmpeg/IO (currently reported as 1), 130 interrupt.
- `demo.json` schema lives in `spec.md`; unknown keys are rejected — update the spec with any field you add.
- `demos/` is git-ignored; `SPLICE_DEMOS` moves the root, `SPLICE_FONT` picks the caption font (.ttf).

## Timing semantics

- `segments[].in/out` are **source** seconds; `out: 0` means end of source.
- Output duration is `(out - in) / speed`; `reverse` flips playback, not timing.
- Refs: bare number or `"t:S"` = output seconds; `"beat:N"` = index in beats.json mapped to output time
  via `music.start - music.offset`; `"action:ID|label"` = source time mapped into the segment containing it
  (reversed segments map from the segment end).
- `snap_end_beat` forces a segment's output end onto that beat; source out shifts by `speed × delta`.
- `end_card.duration` is appended to the timeline; masks default to the body duration.
- Camera: targets are `camera.keys` plus each segment's `zoom`; the spring is integrated in output time with
  fixed 1/480 s substeps, so draft and final frame identically. `camera.snap_on_cut` (default true) snaps at
  segment boundaries.

## Implementation notes

- Reverse segments decode one frame per seek (`ffmpeg -ss ... -frames:v 1`); keep rewind flourishes short.
- Forward segments stream through one ffmpeg pipe per segment and skip/duplicate frames for speed changes.
- Music/SFX are mixed in a second ffmpeg pass over the rendered video; music is padded to the timeline.
- Rendering is single-threaded per frame by design; speed comes from release builds. `cargo test` runs in debug.

## MCP

`splice mcp` is a stdio JSON-RPC server (protocol 2024-11-05) over the same `--json` CLI; `splice mcp --config`
prints the client config block. Tools mirror the loop: `init`, `beats`, `list_windows`, `record`, `plan`,
`still`, `strip`, `render`, `verify`, `export`, `mark`, `doctor`. `still`/`strip` return PNG content.
Never print to stdout in the server except JSON-RPC lines; subprocess output is captured.

## Install and registration

Prebuilt binaries are built by `.github/workflows/release.yml` on `v*` tags (Windows MSVC, macOS arm64/x64,
Linux x86_64) with `checksums.txt` and the installer scripts attached. `install.ps1` / `install.sh` verify the
SHA-256, install to a user directory, run `doctor`, then `splice setup --client auto`.
`splice setup` merges a `splice` entry into omp (`~/.omp/agent/mcp.json`), Claude Desktop, or Codex
(`~/.codex/config.toml`); `--dry-run` prints changes, `--home` overrides the home directory for tests.
