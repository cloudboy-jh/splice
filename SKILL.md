---
name: splice
description: Produce a polished demo video (MP4) from a screen recording or scripted take using the splice CLI/MCP. Use when asked to make, cut, zoom, or re-render a product demo video, or when iterating on demo.json timing.
---

# splice

`splice` turns one `demo.json` plus a take into a 1080p60 H.264 MP4. You edit the JSON; `splice` does cutting, speed ramps, reverse, spring zoom, window cards, captions, masks, click rings, end cards, and the audio mix.

Prefer the MCP server (`splice mcp`) when the client supports it; otherwise call the CLI with `--json`.

## Loop

1. `init(slug)` — creates `demos/<slug>/{demo.json,raw,out}`. Use absolute paths from here on.
2. `record(window: "<title substring>", duration: 20)` — or the user drops `raw/video.mp4`.
   `list_windows()` shows capturable titles.
3. `beats(input: "<local audio or URL>")` — writes `raw/music.wav` and `raw/beats.json`.
4. Edit `demo.json` (schema in `spec.md`; unknown keys are rejected).
5. `plan()` — validates and prints the compiled timeline. Do this after every edit; it catches bad refs before rendering.
6. `still(at: 3.2)` / `strip(at: "0,3,6")` — returns PNGs. **Look at them** before rendering video.
7. `render(draft: true)` — half res/fps, seconds. Iterate here.
8. `render()` — final `out/final.mp4`.
9. `verify()` — dims/fps/duration/audio must match the plan.
10. `export(to: "<post folder>")` — copies `<slug>.mp4`, scaffolds `tweets.md`.

## Semantics you need

- Segment `in`/`out` are **source** seconds; `out: 0` means end of source. Output length is `(out-in)/speed`.
- Refs: number / `"t:S"` = timeline seconds; `"beat:N"` = index in beats.json mapped by `music.start - music.offset`; `"action:ID|label"` = source time mapped into the containing segment.
- `snap_end_beat` puts a segment end on a beat; the source out shifts by `speed × delta`.
- Camera targets: `camera.keys` + segment `zoom`; springs run in timeline time, draft and final frame identically.
- `end_card.duration` is appended after the segments.

## Pitfalls

- Reverse segments decode by seeking per frame: keep them under a couple of seconds.
- Music shorter than the timeline is padded with silence (safe); missing files fail with a path.
- Errors always include a `fix:` line — read it instead of guessing.
- Rendering is deterministic but debug builds are 10× slower; the installed binary is release.
