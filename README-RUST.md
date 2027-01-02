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
  markers, fullscreen. `libmpv-2.dll` ships inside the installer.
- Drag & drop folders, "Open with Ronova" (installer registers file associations),
  single-instance file handoff
- Catppuccin Mocha by default, with six alternate themes. Library cards and panels
  use flat, layered surfaces, with softer depth on playback controls. Existing
  libraries retain their saved theme.
- Closing the Windows window hides it in the system tray by default. Music keeps
  playing and video pauses. Use **Show Ronova**, **Play / Pause** for music, or
  **Quit** from the tray menu. Change **Close to system tray** in Settings.

## Playback bugs fixed vs. the original Electron version

- Dead track IDs no longer break Next/Previous (the player skips removed files)
- Editing a playlist while playing from it updates the live queue
- Audio no longer goes silent after watching a video (single always-attached graph)
- Previous always navigates back; shuffle history only holds real tracks
- Broken files can no longer make the player skip in circles (bounded error streak)

## Build locally (Windows, stable Rust)

```
cargo run --locked
cargo test --locked
cargo build --release --locked
```

Video requires a libmpv client API v2 DLL beside the executable on Windows.
On Linux, Ronova can also load `libmpv.so.2` from the system library path. To
smoke-test MP4 rendering without the GUI on Linux, set `RONOVA_TEST_VIDEO` to
the absolute path of a video that's at least five seconds long and run:

```sh
cargo test --locked load_render_seek_and_close -- --ignored
```

## Build with GitHub Actions

Push this folder to a GitHub repo. The workflow (`.github/workflows/build.yml`) builds on
`windows-latest`, verifies the SHA-256 of a pinned libmpv archive, and produces
`Ronova-Setup-<version>.exe` (NSIS installer; the version is read from `Cargo.toml`).
Download it from the run's **Artifacts** (or from the Release, for `v*` tags).
The build fails if the installer cannot be produced.

## Installer

- Installs to `C:\Program Files\Ronova`, adds Start menu (and optional desktop) shortcuts.
- Optional "Open with" / Default apps registration for audio and video files
  (your current default players are not changed).
- Upgrades in place: choose **Quit** from the Ronova tray menu before running the newer setup.
- Quit Ronova from the tray menu before uninstalling. Silent setup and uninstall exit with code 1 if the installed executable is locked.
- Uninstall from Settings → Apps; it asks before deleting `%APPDATA%\ronova`.
- Unsigned, so Windows SmartScreen may show "Windows protected your PC": More info → Run anyway.

## Using it

- Add a folder (Settings → Add folder, or drag one into the window). Files are never
  copied; Ronova stores paths and tags in SQLite at `%APPDATA%\ronova\library.db`.
- In Windows Explorer, use **Open with → Ronova** to open media in the existing
  window, including from the tray. Selecting multiple songs queues them.
  Video selections play in order, followed by any songs from a mixed selection.
- Select the track title in the playback bar to see Now Playing with
  lyrics and the visualizer.
- Lyrics: put `song.lrc` next to `song.flac` and rescan. Subtitles: `movie.srt` /
  `.vtt` next to the video load automatically.
- Video keys: Space/K play, ←/→ seek 5s, J/L seek 10s, M mute, B add marker, Esc close.
- Open the data folder from Settings.

## Music, Videos and Convert

- **Music** has Now Playing, the library in List or Compact view, Artists,
  Albums, the music equalizer, custom playlists and Favourites.
- **Videos** has Now Playing, the video library, folders, a separate video
  equalizer and Favourites. Leaving the Videos tab pauses video playback.
- **Convert** accepts media files and supports audio extraction, MP4 and WebM
  encoding, and MP4 remuxing. Choose an existing output folder or use the source
  folder. Ronova adds a suffix to each output name.

The converter looks for `ffmpeg` and `ffprobe` beside the executable or on PATH.
On Windows, use a build with the encoders required by your presets (for example,
`libx264` for H.264 and `libvpx-vp9` for WebM). Run the conversion test with both
programs on PATH:

```sh
cargo test --locked converts_audio_video_and_remuxes -- --ignored
```

## Known limits (v1)

- Visualizer/DSP **JavaScript plugins** from the Electron version do not carry over;
  themes/DSP/visualizers are built in instead.
- Video thumbnails are not generated at scan time (duration/resolution are picked up
  on first playback and saved).
- Media keys (SMTC integration) are not wired up yet.
- The picture-in-picture button from the Electron version is not implemented.
