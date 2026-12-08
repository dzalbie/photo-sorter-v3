# Changelog

All notable changes to Photo Sorter V3 are documented here. Release
bodies are generated from the section matching the git tag.

## Unreleased

Media support: sort more than camera photos.

- **New photo formats**: GIF, HEIC/HEIF (iPhone).
- **HEIC on Windows**: decoded through WIC ("HEIF Image Extensions" from the
  Microsoft Store), or by the bundled ffmpeg when the Store codecs are
  missing, and converted to JPEG like RAW previews, so zoom, compare
  and the focus meter work. Date, camera and ISO come from the
  HEIC's EXIF, falling back to Windows metadata. If both decoders fail the
  viewer shows "Pasang HEIF Image Extensions dari Microsoft Store" with a
  placeholder; rating, pick and export still work, and placeholder
  thumbnails are not cached so real ones appear once the codec is installed.
- **GIF**: thumbnails and the focus score use the first frame; the viewer
  animates GIFs in an `<img>` over the canvas, and zoom/pan/rotate switch
  to the static first frame.
- **Video**: MP4, MOV, M4V (incl. iPhone HEVC) and raw HEVC. Records carry
  `media_type` ("image"/"video") and, on Windows, `duration_secs`.
  Filmstrip thumbnails come from the Windows Shell thumbnail API (cached in
  the existing DB), with ffmpeg as an optional fallback and a generic video
  icon otherwise; a `▶ m:ss` badge marks videos. Videos play in the viewer
  via the asset protocol (Ctrl+Space play/pause, Ctrl+Left/Right seek 5s,
  Ctrl+Shift+M mute; volume remembered) and are rated, picked, undone,
  exported and trashed like photos. Compare mode and the focus meter are
  hidden for videos. Unplayable clips show "Pasang HEVC Video Extensions
  dari Microsoft Store" and keep a still frame.
- **Export**: videos use a fast fingerprint (sha1 of size + first/last
  4 MiB, stored as `fast1:…`) instead of hashing the whole file; photo
  sha1s are now streamed instead of read into memory. Old checkpoints still
  verify.
- **Performance**: image/thumbnail decoding no longer runs on the UI thread.
- **Security**: the asset protocol used for video playback is scoped at
  runtime to the opened folder only.
- **ffmpeg bundled on Windows**: the installer ships an LGPL FFmpeg build
  (BtbN/FFmpeg-Builds) as `ffmpeg.exe` next to the app, so HEIC photos open
  without the paid HEVC codec and video thumbnails work for any codec.
  iPhone HEIC grids are decoded whole and upright (tested in CI on Windows
  with a grid + rotation fixture). HEVC *playback* still needs the Store
  codec.
- **Fix: HEIC shown rotated** (e.g. upside down) in the main viewer while the
  thumbnail was right: Windows' decoder already returns upright pixels and
  the viewer rotated them again by the EXIF orientation. HEIF orientation is
  no longer applied, and a one-time DB migration (schema v6) resets the
  stored rotation of HEIC/HEIF files.
- **CI**: pull requests build the Windows installers (.exe/.msi) and
  attach them as workflow artifacts. Windows builds (PR and release) fetch
  ffmpeg and bundle it via `src-tauri/tauri.ffmpeg.conf.json`.

Decisions (simplest option where unsure):
- Video shortcuts are fixed `Ctrl` combos rather than new remappable
  actions, so default and custom bindings (1/2/3, Space, N/P...) can't clash.
- Placeholder thumbnails (missing codec) are not cached, so real ones
  appear after installing the codec; real thumbnails use the existing cache.
- Video duration comes from Windows metadata only; elsewhere the badge
  shows just `▶`.
- A GIF stays static (first frame) once zoomed, panned or rotated until
  you move to another item and back.
- The fast video fingerprint does not detect same-size edits in the middle
  of a file (see docs/checkpoint.md).
- Raw `.hevc` streams (requested earlier) stay supported as poster-only.
- ffmpeg is fetched at build time from BtbN's rolling "latest" LGPL build
  rather than vendored in git (it is ~100 MB); the standalone `.exe` in the
  artifact needs the `ffmpeg.exe` beside it for the fallback.
- HEVC videos are not converted for playback (that would mean transcoding
  every clip); they keep a still frame and can be rated/exported.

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
