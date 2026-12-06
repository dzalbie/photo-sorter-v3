# Changelog

All notable changes to Photo Sorter V3 are documented here. Release
bodies are generated from the section matching the git tag.

## Unreleased

Media support: sort more than camera photos.

- **New photo formats**: GIF, HEIC/HEIF (iPhone).
- **HEIC on Windows**: decoded through WIC ("HEIF Image Extensions" from the
  Microsoft Store) and converted to JPEG like RAW previews, so zoom, compare
  and the focus meter work. Date, camera, ISO and orientation come from the
  HEIC's EXIF, falling back to Windows metadata. If the codec is missing the
  viewer shows "Pasang HEIF Image Extensions dari Microsoft Store" with a
  placeholder; rating, pick and export still work, and placeholder
  thumbnails are not cached so real ones appear once the codec is installed.
- **Video**: MP4, MOV, M4V and raw HEVC. Filmstrip thumbnails come from
  ffmpeg (optional, PATH or next to the .exe), else the Windows Explorer
  thumbnail, else a placeholder. Videos play in the viewer
  (Ctrl+Space play/pause, Ctrl+Left/Right seek 5s) and are rated, picked,
  exported and trashed like photos.
- **Performance**: image/thumbnail decoding no longer runs on the UI thread.
- **Security**: the asset protocol used for video playback is scoped at
  runtime to the opened folder only.
- **CI**: pull requests build the Windows installers (.exe/.msi) and
  attach them as workflow artifacts.

## v3.2.0

The de-slop release: two-agent audit of every line, 24 tracked bugs fixed.

- **Performance**: raw-byte IPC (no more JSON number arrays for image data),
  dedicated DB connection for the thumbnail batch (UI never queues behind
  folder indexing), single async EXIF path.
- **Safety**: real SHA1 integrity checks on export/restore checkpoints,
  export never clobbers an existing file, restore refuses tampered files,
  failed trash is reported honestly (no silent permanent delete).
- **Data**: SQLite is the single source of truth for ratings/rotation/pick
  (removed three drifting in-memory caches); versioned schema migration to
  v5; dead `hud_widgets` feature and never-written columns dropped.
- **Errors**: typed `AppError` across the backend; silent `.catch(() => {})`
  in the UI replaced with visible toasts.
- **Frontend**: `app.ts` god class split into modules; native confirm/prompt
  replaced with in-app dialogs plus keyboard modal guard; Windows folder
  tree fix; debounced search; user input HTML-escaped.
- **Gamepad**: Web API path only; the never-listened-to Rust gilrs event
  loop is gone.
- **Tooling**: npm everywhere (bun removed), CSP enabled, self-hosted fonts,
  Tauri 2.11 stable, CI runs Rust + frontend test suites, release notes are
  generated from this file.
- **Tests**: 38 Rust + 22 frontend tests (was: 9).

## v3.1.0

- **JPG performance**: Fast-path dimension check skips full decode for small images
- **Cross-platform**: Proper Cmd/Ctrl key handling on macOS, trash fallback, CI builds for all platforms
- **RAW handling**: Optimized preview extraction for non-RAW files
- **Info panel**: EXIF data, filename, dimensions
- **UI**: Better HUD, settings persistence, toast positions
