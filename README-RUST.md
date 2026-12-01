# Ronova (Rust edition)

A private, local-only media center for Windows — the Electron/React app rewritten
entirely in Rust: **iced** (tiny-skia/wgpu) for the UI, **symphonia + cpal** for
audio, **biquad** for the 10-band EQ, **rustfft** for the visualizers,
**libmpv** (runtime-loaded) for video, **rusqlite** for the library and
**lofty** for tags. No network requests, no telemetry, no Chromium.

## Features

- Music library: albums / artists / songs, tags + artwork from **lofty**, `.lrc` lyrics
- Playlists (create, add, remove) — and the queue stays in sync with the playlist it was started from
- 10-band equalizer + preamp applied in the output callback (real biquads, not presets)
- Three live visualizers driven by rustfft (Fluid Mesh, Frequency Bars, Circular Scope)
- Cinema-style video player via **libmpv**: hardware decode (H.264/H.265/AV1 via your GPU),
  subtitles (.srt/.vtt sidecars or load your own), audio track switching, speed,
  markers, fullscreen. `libmpv-2.dll` ships with the installer and portable zip.
- Drag & drop folders, "Open with Ronova" (installer registers file associations),
  single-instance file handoff
- Five themes (Catppuccin Mocha, Dracula, Tokyo Night, Nord, OLED Glass)

## Playback bugs fixed vs. the original Electron version

- Dead track IDs no longer break Next/Previous (the player skips removed files)
- Editing a playlist while playing from it updates the live queue
- Audio no longer goes silent after watching a video (single always-attached graph)
- Previous always navigates back; shuffle history only holds real tracks
- Broken files can no longer make the player skip in circles (bounded error streak)

## Build locally (Windows, Rust 1.75+)

```
cargo run            # dev
cargo build --release
```

## Build with GitHub Actions

Push this folder to a GitHub repo — the included workflow (`.github/workflows/build.yml`)
builds on `windows-latest`, downloads a fresh `libmpv-2.dll`, produces
`Ronova-Portable-<tag>.zip` and `Ronova-Setup-<tag>.exe` (NSIS) as artifacts.

## Using it

- Add a folder (Settings → Add folder, or drag one into the window). Files are never
  copied; Ronova stores paths and tags in SQLite at `%APPDATA%\ronova\library.db`.
- Lyrics: put `song.lrc` next to `song.flac` and rescan. Subtitles: `movie.srt` /
  `.vtt` next to the video load automatically.
- Video keys: Space/K play, ←/→ seek 5s, J/L seek 10s, M mute, B add marker, Esc close.
- Open the data folder from Settings.

## Known limits (v1)

- Visualizer/DSP **JavaScript plugins** from the Electron version do not carry over;
  themes/DSP/visualizers are built in instead.
- Video thumbnails are not generated at scan time (duration/resolution are picked up
  on first playback and saved).
- Media keys (SMTC integration) are not wired up yet.
- The picture-in-picture button from the Electron version is not implemented.
