# splice

![splice](assets/readme.jpeg)

Demo videos from a timeline file, for agents. Rust + ffmpeg. No browser, no GUI timeline, no manual editing.

You describe the take as `demo.json`; `splice` cuts, speeds, reverses, zooms, cards, captions, and mixes audio, then renders MP4.

## Install

Prebuilt binary, no Rust required.

Windows:

```powershell
irm https://github.com/cloudboy-jh/splice/releases/latest/download/install.ps1 | iex
```

macOS / Linux:

```bash
curl -fsSL https://github.com/cloudboy-jh/splice/releases/latest/download/install.sh | bash
```

The installer verifies the SHA-256, installs to `%LOCALAPPDATA%\splice` (`~/.local/splice`), runs `doctor`, and registers splice with any MCP client it finds (`omp`, Claude Desktop, Codex). Options: `-NoSetup` / `--no-setup`, `-FromSource` / `--from-source`, `-Version v0.1.0`.

Private repo? Export `GH_TOKEN` before running the installer.

From source:

```bash
cargo install --path crates/splice-cli
```

### Register MCP by hand

```powershell
splice setup --client auto        # or omp, desktop, codex, claude-code
splice setup --dry-run            # show what would change
splice mcp --config               # print the raw client config
```

Claude Code: `claude mcp add splice -- "<path to splice>" mcp`.

## Use it from an agent (MCP)

`splice mcp` is a stdio MCP server. Tools: `init`, `beats`, `list_windows`, `record`, `plan`, `still`, `strip`, `render`, `verify`, `export`, `mark`, `doctor`.

`still` and `strip` return PNG content, so the agent looks at frames instead of guessing. Paths can be absolute; the server runs commands with the existing `--json` CLI contract.

## The loop

```
init(compi-0.10.2)
record(window: "Compi", duration: 20)      # or drop a take in raw/video.mp4
beats(input: "/music/track.mp3")
# edit demo.json
plan()
still(at: 3.2)                             # look at the frame
strip(at: "0,3,6")
render(draft: true)
render()
verify()
export(to: "Compi/Twitter/0.10.2")
```

## demo.json

```json
{
  "slug": "compi-0.10.2",
  "output": { "width": 1920, "height": 1080, "fps": 60 },
  "source": "raw/video.mp4",
  "actions": "raw/actions.jsonl",
  "beats": "raw/beats.json",
  "music": { "file": "raw/music.wav", "start": 0, "offset": 12.4, "gain_db": -6, "fade_out": 1.2 },
  "segments": [
    { "in": 0, "out": 4.5, "zoom": { "scale": 1.4, "at": "action:0" }, "caption": "Every split glides into place" },
    { "in": 4.5, "out": 9.0, "card": 0.88, "snap_end_beat": 16 },
    { "in": 9.0, "out": 0, "speed": 6, "reverse": true, "cursor_trail": true }
  ],
  "sfx": [ { "t": 3.2, "file": "assets/attention.wav" } ],
  "end_card": { "duration": 2.5, "logo": "assets/eye.png", "title": "Compi 0.10.2", "subtitle": "compi.dev", "bg_blur": true }
}
```

- `in`/`out` are source seconds; `out: 0` = end of source.
- Refs: `3.2` or `"t:3.2"` = timeline seconds, `"beat:8"`, `"action:0"` / `"action:send prompt"`.
- Unknown keys are rejected, and errors name the field plus a fix.

## CLI

```
splice setup [--client auto|omp|desktop|codex|claude-code] [--dry-run]
splice init <slug>
splice record --window <title substring> [--duration S] [--script cmd]
splice beats <audio-or-url> --demo <demo.json>
splice plan <demo.json>
splice still <demo.json> --at S [--draft]
splice strip <demo.json> --at 0,3,6 [--draft]
splice render <demo.json> [--draft] [--only-audio] [--force]
splice verify <demo.json>
splice export <demo.json> --to <dir> [--screenshot cmd]
splice mcp [--config]
splice doctor
```

Every command accepts `--json`. Success prints one line; failures print `error:` and `fix:` on stderr.

## Limits

- `record` is Windows-only in this build (gdigrab, CFR 60, click logging). macOS needs ScreenCaptureKit.
- Reverse segments seek per frame; keep rewind flourishes short.
- Captions use a single system font (`SPLICE_FONT` overrides).
- `demos/` is git-ignored; `SPLICE_DEMOS` moves the root.
- Releases are built on `v*` tags by GitHub Actions; there is no auto-update.
