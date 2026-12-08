//! Decoding for media the `image` crate cannot read on its own:
//! HEIC/HEIF stills and video files (MP4, MOV, M4V, raw HEVC streams).
//!
//! Strategy, in order of preference:
//! * HEIC/HEIF: Windows Imaging Component (uses the "HEIF Image Extensions"
//!   codec that Windows 10/11 ships or installs from the Store), then ffmpeg.
//! * Video frames: ffmpeg (if installed), then the Windows Shell thumbnail
//!   (the same frame Explorer shows), then a neutral "video" placeholder so
//!   the clip can still be sorted.
//!
//! ffmpeg is looked up in this order: `PHOTO_SORTER_FFMPEG` env var, an
//! `ffmpeg(.exe)` next to the app executable, then `ffmpeg` on PATH.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use image::{DynamicImage, ImageReader, Rgb, RgbImage};

use crate::constants::{is_heif, is_video};

/// Shown (and returned as the preview error) when a HEIC/HEIF still cannot
/// be decoded on Windows: the codec ships as a Store extension.
#[cfg(windows)]
pub const HEIF_CODEC_MISSING: &str = "Pasang HEIF Image Extensions dari Microsoft Store";
#[cfg(not(windows))]
pub const HEIF_CODEC_MISSING: &str = "HEIC/HEIF preview needs ffmpeg 7.1+ on PATH";

/// HEIC pixels are HEVC-coded: with the HEIF extension present but the HEVC
/// one missing, WIC opens the file and then fails to decode it.
pub const HEVC_FOR_HEIF_MISSING: &str =
    "Pasang HEVC Video Extensions dari Microsoft Store (dibutuhkan untuk foto HEIC)";

/// The message for a HEIC/HEIF preview that could not be decoded.
pub fn heif_failure_message() -> &'static str {
    if heif_decoder_installed() { HEVC_FOR_HEIF_MISSING } else { HEIF_CODEC_MISSING }
}

/// Result of [`decode_special`] for a file type this module handles.
pub enum Special {
    /// A decoded still / representative video frame.
    Frame(DynamicImage),
    /// The type is ours but no decoder could read it (missing codec,
    /// no ffmpeg, corrupt file). Callers fall back to a placeholder.
    Unavailable,
}

/// Decodes HEIF stills and video frames. Returns `None` for every other
/// file type (those go through the regular `image` crate path).
/// `max_dim` lets ffmpeg/Windows scale down while decoding.
pub fn decode_special<P: AsRef<Path>>(path: P, max_dim: Option<u32>) -> Option<Special> {
    let path = path.as_ref();
    let frame = if is_heif(path) {
        decode_heif(path, max_dim)
    } else if is_video(path) {
        decode_video_frame(path, max_dim)
    } else {
        return None;
    };
    Some(frame.map_or(Special::Unavailable, Special::Frame))
}

/// Placeholder for a file of a type handled here that could not be decoded.
pub fn placeholder_for<P: AsRef<Path>>(path: P) -> DynamicImage {
    if is_video(path) { video_placeholder() } else { photo_placeholder() }
}

fn decode_heif(path: &Path, max_dim: Option<u32>) -> Option<DynamicImage> {
    // Windows: WIC first (needs the Store's HEIF + HEVC extensions). It
    // decodes at full size; the caller scales. The Shell thumbnail is not
    // used for HEIF: it needs the same codec, and on failure it would hand
    // back a generic icon instead of the photo.
    #[cfg(windows)]
    {
        if let Some(img) = win::wic_decode(path) {
            return Some(img);
        }
    }
    // Everywhere else, and on Windows without the codecs: the bundled ffmpeg.
    ffmpeg_still(path, max_dim)
}

/// Camera metadata from the Windows property system (backed by the WIC
/// metadata handlers). Used when the EXIF parser can't read a file.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ShellPhotoMeta {
    pub camera_model: Option<String>,
    /// "YYYY-MM-DDTHH:MM:SS" (UTC as stored by Windows).
    pub date_taken: Option<String>,
    pub iso: Option<i32>,
}

pub fn shell_photo_metadata<P: AsRef<Path>>(path: P) -> Option<ShellPhotoMeta> {
    #[cfg(windows)]
    {
        win::shell_metadata(path.as_ref())
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        None
    }
}

/// True when Windows can decode HEIF stills (exposed for diagnostics/tests).
pub fn heif_decoder_installed() -> bool {
    #[cfg(windows)]
    {
        win::heif_decoder_installed()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn decode_video_frame(path: &Path, max_dim: Option<u32>) -> Option<DynamicImage> {
    // Windows: the Shell thumbnail (same frame Explorer shows; covers HEVC
    // when "HEVC Video Extensions" is installed). ffmpeg is an optional
    // fallback for codecs Windows can't thumbnail.
    #[cfg(windows)]
    {
        if let Some(img) = win::shell_thumbnail(path, max_dim.unwrap_or(1920)) {
            return Some(img);
        }
    }
    ffmpeg_video_frame(path, max_dim)
}

/// Video length in seconds from Windows metadata (System.Media.Duration).
/// Other platforms: unknown.
pub fn video_duration_secs<P: AsRef<Path>>(path: P) -> Option<f64> {
    #[cfg(windows)]
    {
        win::media_duration_secs(path.as_ref())
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        None
    }
}

// ---------------------------------------------------------------------------
// ffmpeg
// ---------------------------------------------------------------------------

fn ffmpeg_command(bin: &Path) -> Command {
    let mut cmd = Command::new(bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.stdin(Stdio::null()).stderr(Stdio::null());
    cmd
}

fn find_ffmpeg() -> Option<&'static Path> {
    static FFMPEG: OnceLock<Option<PathBuf>> = OnceLock::new();
    FFMPEG
        .get_or_init(|| {
            let exe_name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
            let mut candidates: Vec<PathBuf> = Vec::new();
            if let Some(p) = std::env::var_os("PHOTO_SORTER_FFMPEG") {
                candidates.push(PathBuf::from(p));
            }
            if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
                candidates.push(dir.join(exe_name));
            }
            candidates.push(PathBuf::from(exe_name));
            candidates.into_iter().find(|bin| {
                ffmpeg_command(bin)
                    .arg("-version")
                    .stdout(Stdio::null())
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
            })
        })
        .as_deref()
}

/// True when an ffmpeg binary was found (exposed for the UI/diagnostics).
pub fn ffmpeg_available() -> bool {
    find_ffmpeg().is_some()
}

/// Grabs one video frame as PNG through a pipe. It seeks ~1s in (the very
/// first frame is often black) and retries at 0 for shorter clips.
/// ffmpeg applies the phone's rotation metadata automatically.
fn ffmpeg_video_frame(path: &Path, max_dim: Option<u32>) -> Option<DynamicImage> {
    let bin = find_ffmpeg()?;
    for seek in ["1", "0"] {
        let mut cmd = ffmpeg_command(bin);
        cmd.args(["-v", "error", "-nostdin"]);
        if seek != "0" {
            cmd.args(["-ss", seek]);
        }
        cmd.arg("-i").arg(path);
        cmd.args(["-map", "0:v:0", "-frames:v", "1", "-an", "-sn", "-dn"]);
        if let Some(m) = max_dim {
            cmd.args([
                "-vf",
                &format!("scale='min({m},iw)':'min({m},ih)':force_original_aspect_ratio=decrease"),
            ]);
        }
        cmd.args(["-f", "image2pipe", "-c:v", "png", "-"]);
        let out = match cmd.stdout(Stdio::piped()).output() {
            Ok(o) => o,
            Err(_) => return None,
        };
        if out.stdout.is_empty() {
            continue;
        }
        if let Ok(img) = ImageReader::new(std::io::Cursor::new(&out.stdout))
            .with_guessed_format()
            .ok()?
            .decode()
        {
            return Some(img);
        }
    }
    None
}

/// Decodes a HEIF still with ffmpeg. iPhone photos are a grid of HEVC tiles;
/// ffmpeg (7.1+) assembles the grid and applies the container rotation only
/// with its default stream selection, so no `-map` and no `-vf` here (a
/// filter on the assembled grid is refused); scaling happens afterwards.
fn ffmpeg_still(path: &Path, max_dim: Option<u32>) -> Option<DynamicImage> {
    let bin = find_ffmpeg()?;
    let mut cmd = ffmpeg_command(bin);
    cmd.args(["-v", "error", "-nostdin", "-i"]).arg(path);
    cmd.args(["-frames:v", "1", "-an", "-sn", "-dn"]);
    cmd.args(["-f", "image2pipe", "-c:v", "png", "-compression_level", "0", "-"]);
    let out = cmd.stdout(Stdio::piped()).output().ok()?;
    if out.stdout.is_empty() {
        return None;
    }
    let img = ImageReader::new(std::io::Cursor::new(&out.stdout))
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    Some(match max_dim {
        Some(m) if img.width().max(img.height()) > m => {
            img.resize(m, m, image::imageops::FilterType::Triangle)
        }
        _ => img,
    })
}

// ---------------------------------------------------------------------------
// Placeholder
// ---------------------------------------------------------------------------

/// A dark 16:9 card with a "play" triangle, used when no frame can be
/// extracted (no ffmpeg and no Windows thumbnail handler for the codec).
pub fn video_placeholder() -> DynamicImage {
    let (w, h) = (640u32, 360u32);
    let mut img = RgbImage::from_pixel(w, h, Rgb([24, 24, 32]));
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let r = 70.0f32;
    for y in 0..h {
        for x in 0..w {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            if dx * dx + dy * dy <= r * r {
                img.put_pixel(x, y, Rgb([56, 56, 72]));
            }
            // Triangle pointing right.
            let tx = x as f32;
            if tx >= cx - 25.0 && tx <= cx + 35.0 && dy.abs() <= (cx + 35.0 - tx) * 0.58 {
                img.put_pixel(x, y, Rgb([220, 220, 230]));
            }
        }
    }
    DynamicImage::ImageRgb8(img)
}

/// A dark 3:2 card with a framed "mountain" glyph, used for photos whose
/// codec is missing (HEIC without the Store extension). The file can still
/// be rated, picked and exported.
pub fn photo_placeholder() -> DynamicImage {
    let (w, h) = (600u32, 400u32);
    let mut img = RgbImage::from_pixel(w, h, Rgb([24, 24, 32]));
    let (fx0, fy0, fx1, fy1) = (200i32, 120i32, 400i32, 280i32);
    let fg = Rgb([200, 200, 214]);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let inside = x >= fx0 && x <= fx1 && y >= fy0 && y <= fy1;
            let border = inside && (x - fx0 < 6 || fx1 - x < 6 || y - fy0 < 6 || fy1 - y < 6);
            // Mountain: triangle with apex (270,170), base y=274 from 210 to 330.
            let mountain = (170..=274).contains(&y) && (x - 270).abs() <= (y - 170) * 60 / 104;
            // Sun.
            let sun = (x - 350) * (x - 350) + (y - 165) * (y - 165) <= 16 * 16;
            if border || (inside && (mountain || sun)) {
                img.put_pixel(x as u32, y as u32, fg);
            }
        }
    }
    DynamicImage::ImageRgb8(img)
}

/// Windows FILETIME (100ns ticks since 1601-01-01 UTC) to the local-time
/// "YYYY-MM-DDTHH:MM:SS" string the EXIF path produces.
#[cfg_attr(not(windows), allow(dead_code))]
fn filetime_to_local_iso(ticks: u64) -> Option<String> {
    const EPOCH_DIFF_SECS: i64 = 11_644_473_600;
    let secs = (ticks / 10_000_000) as i64 - EPOCH_DIFF_SECS;
    let utc = chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0)?;
    Some(utc.with_timezone(&chrono::Local).format("%Y-%m-%dT%H:%M:%S").to_string())
}

// ---------------------------------------------------------------------------
// Windows: WIC (HEIC) + Shell thumbnails (video / anything Explorer previews)
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use image::{DynamicImage, RgbaImage};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{FILETIME, GENERIC_READ, SIZE};
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::Storage::EnhancedStorage::{
        PKEY_Media_Duration, PKEY_Photo_CameraModel, PKEY_Photo_DateTaken, PKEY_Photo_ISOSpeed,
    };
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::System::Com::StructuredStorage::{
        PropVariantToFileTime, PropVariantToStringAlloc, PropVariantToUInt32, PropVariantToUInt64,
    };
    use windows::Win32::System::Variant::PSTF_UTC;
    use windows::Win32::UI::Shell::PropertiesSystem::{
        IPropertyStore, SHGetPropertyStoreFromParsingName, GPS_DEFAULT,
    };
    use windows::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
    };
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_ContainerFormatHeif, GUID_WICPixelFormat32bppRGBA, IWICImagingFactory,
        WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK,
        SIIGBF_THUMBNAILONLY,
    };

    /// Initializes COM for this thread if needed; uninitializes on drop only
    /// when we were the ones who initialized it.
    struct ComGuard(bool);
    impl ComGuard {
        fn new() -> Self {
            // STA is what the Shell (thumbnail/property handlers) expects.
            // S_OK / S_FALSE => we own a reference; RPC_E_CHANGED_MODE =>
            // the thread already has an MTA apartment, which works as well.
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
            ComGuard(hr.is_ok())
        }
    }
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    fn wide(path: &Path) -> Vec<u16> {
        // Stored paths use forward slashes; Win32 parsing wants backslashes.
        let s = path.as_os_str().to_string_lossy().replace('/', "\\");
        std::ffi::OsStr::new(&s).encode_wide().chain(std::iter::once(0)).collect()
    }

    pub fn wic_decode(path: &Path) -> Option<DynamicImage> {
        let _com = ComGuard::new();
        let w = wide(path);
        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            let decoder = factory
                .CreateDecoderFromFilename(
                    PCWSTR(w.as_ptr()),
                    None,
                    GENERIC_READ,
                    WICDecodeMetadataCacheOnDemand,
                )
                .ok()?;
            let frame = decoder.GetFrame(0).ok()?;
            let converter = factory.CreateFormatConverter().ok()?;
            converter
                .Initialize(
                    &frame,
                    &GUID_WICPixelFormat32bppRGBA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .ok()?;
            let (mut width, mut height) = (0u32, 0u32);
            converter.GetSize(&mut width, &mut height).ok()?;
            if width == 0 || height == 0 {
                return None;
            }
            let stride = width * 4;
            let mut buf = vec![0u8; (stride * height) as usize];
            converter.CopyPixels(std::ptr::null(), stride, &mut buf).ok()?;
            RgbaImage::from_raw(width, height, buf).map(DynamicImage::ImageRgba8)
        }
    }

    /// Whether a WIC decoder for the HEIF container is registered (the
    /// "HEIF Image Extensions" Store package).
    pub fn heif_decoder_installed() -> bool {
        let _com = ComGuard::new();
        unsafe {
            let Ok(factory) = CoCreateInstance::<_, IWICImagingFactory>(
                &CLSID_WICImagingFactory,
                None,
                CLSCTX_INPROC_SERVER,
            ) else {
                return false;
            };
            factory.CreateDecoder(&GUID_ContainerFormatHeif, std::ptr::null()).is_ok()
        }
    }

    fn prop_string(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
        unsafe {
            let pv = store.GetValue(key).ok()?;
            if pv.is_empty() {
                return None;
            }
            let pw = PropVariantToStringAlloc(&pv).ok()?;
            let out = pw.to_string().ok();
            CoTaskMemFree(Some(pw.0 as *const c_void));
            out.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
        }
    }

    fn prop_u32(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<u32> {
        unsafe {
            let pv = store.GetValue(key).ok()?;
            if pv.is_empty() {
                return None;
            }
            PropVariantToUInt32(&pv).ok()
        }
    }

    fn prop_date(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
        unsafe {
            let pv = store.GetValue(key).ok()?;
            if pv.is_empty() {
                return None;
            }
            let ft: FILETIME = PropVariantToFileTime(&pv, PSTF_UTC).ok()?;
            let ticks = ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64;
            super::filetime_to_local_iso(ticks)
        }
    }

    /// Camera model, date taken and ISO through the Windows
    /// property system (the WIC metadata handlers behind Explorer's
    /// "Details" tab).
    pub fn shell_metadata(path: &Path) -> Option<super::ShellPhotoMeta> {
        let _com = ComGuard::new();
        let w = wide(path);
        let store: IPropertyStore =
            unsafe { SHGetPropertyStoreFromParsingName(PCWSTR(w.as_ptr()), None, GPS_DEFAULT).ok()? };
        let meta = super::ShellPhotoMeta {
            camera_model: prop_string(&store, &PKEY_Photo_CameraModel),
            date_taken: prop_date(&store, &PKEY_Photo_DateTaken),
            iso: prop_u32(&store, &PKEY_Photo_ISOSpeed).map(|v| v as i32).filter(|v| *v > 0),
        };
        if meta == super::ShellPhotoMeta::default() { None } else { Some(meta) }
    }

    /// System.Media.Duration is in 100 ns units.
    pub fn media_duration_secs(path: &Path) -> Option<f64> {
        let _com = ComGuard::new();
        let w = wide(path);
        unsafe {
            let store: IPropertyStore =
                SHGetPropertyStoreFromParsingName(PCWSTR(w.as_ptr()), None, GPS_DEFAULT).ok()?;
            let pv = store.GetValue(&PKEY_Media_Duration).ok()?;
            if pv.is_empty() {
                return None;
            }
            let ticks = PropVariantToUInt64(&pv).ok()?;
            (ticks > 0).then(|| ticks as f64 / 10_000_000.0)
        }
    }

    /// The thumbnail Explorer would show (works for MP4/MOV, and HEVC/HEIC
    /// when the Microsoft codec extensions are installed).
    pub fn shell_thumbnail(path: &Path, size: u32) -> Option<DynamicImage> {
        let _com = ComGuard::new();
        let w = wide(path);
        unsafe {
            let factory: IShellItemImageFactory =
                SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None).ok()?;
            let side = size.clamp(64, 2560) as i32;
            let hbmp = factory
                .GetImage(SIZE { cx: side, cy: side }, SIIGBF_BIGGERSIZEOK | SIIGBF_THUMBNAILONLY)
                .ok()?;
            let obj = HGDIOBJ(hbmp.0);

            let mut bm = BITMAP::default();
            let got = GetObjectW(
                obj,
                std::mem::size_of::<BITMAP>() as i32,
                Some(&mut bm as *mut BITMAP as *mut c_void),
            );
            if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
                let _ = DeleteObject(obj);
                return None;
            }
            let (bw, bh) = (bm.bmWidth as u32, bm.bmHeight as u32);

            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: bw as i32,
                    biHeight: -(bh as i32), // top-down rows
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut buf = vec![0u8; (bw * bh * 4) as usize];
            let hdc = GetDC(None);
            let lines = GetDIBits(
                hdc,
                hbmp,
                0,
                bh,
                Some(buf.as_mut_ptr() as *mut c_void),
                &mut info,
                DIB_RGB_COLORS,
            );
            ReleaseDC(None, hdc);
            let _ = DeleteObject(obj);
            if lines == 0 {
                return None;
            }
            // BGRA -> RGBA, force opaque (shell bitmaps often have alpha 0).
            for px in buf.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
                px[3] = 255;
            }
            RgbaImage::from_raw(bw, bh, buf).map(DynamicImage::ImageRgba8)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::GenericImageView;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures").join(name)
    }

    #[test]
    fn non_special_files_are_left_to_the_image_crate() {
        assert!(decode_special("/x/a.jpg", Some(100)).is_none());
        assert!(decode_special("/x/a.gif", Some(100)).is_none());
    }

    #[test]
    fn unreadable_media_reports_unavailable() {
        for p in ["/definitely/not/here.mp4", "/definitely/not/here.heic"] {
            assert!(matches!(decode_special(p, Some(200)), Some(Special::Unavailable)), "{p}");
        }
    }

    /// iPhone-style HEIC (2x2 grid of HEVC tiles, cropped to 128x96, with
    /// `irot` = 90 degrees clockwise) decoded through ffmpeg. CI sets
    /// PHOTO_SORTER_REQUIRE_FFMPEG on Windows, where ffmpeg is bundled with
    /// the app; elsewhere the test only runs if that variable is set.
    #[test]
    fn ffmpeg_decodes_iphone_style_grid_heic_upright() {
        if std::env::var_os("PHOTO_SORTER_REQUIRE_FFMPEG").is_none_or(|v| v.is_empty()) {
            return;
        }
        assert!(ffmpeg_available(), "ffmpeg required but not found");
        let img = ffmpeg_still(&fixture("grid_rotated.heic"), None).expect("grid HEIC should decode");
        assert_eq!(img.dimensions(), (96, 128), "whole grid, rotated to portrait");
        let rgb = img.to_rgb8();
        let px = |x: u32, y: u32| rgb.get_pixel(x, y).0;
        // Tiles: red | green over blue | yellow; after a clockwise turn the
        // top-left is blue and the top-right is red.
        let [r, g, b] = px(10, 10);
        assert!(b > 200 && r < 60 && g < 60, "top-left should be blue: {:?}", [r, g, b]);
        let [r, g, b] = px(85, 10);
        assert!(r > 200 && g < 60 && b < 60, "top-right should be red: {:?}", [r, g, b]);
        // Scaling keeps the aspect ratio.
        let small = ffmpeg_still(&fixture("grid_rotated.heic"), Some(64)).unwrap();
        assert_eq!(small.dimensions(), (48, 64));
    }

    #[test]
    fn placeholders_match_media_kind() {
        assert_eq!(placeholder_for("a.MOV").dimensions(), (640, 360));
        assert_eq!(placeholder_for("a.HEIC").dimensions(), (600, 400));
    }

    #[test]
    fn filetime_conversion_round_numbers() {
        // 2024-05-17T10:20:30Z in FILETIME ticks.
        let secs: u64 = 1_715_941_230 + 11_644_473_600;
        let iso = filetime_to_local_iso(secs * 10_000_000).unwrap();
        assert_eq!(iso.len(), 19);
        assert!(iso.starts_with("2024-05-1"), "{iso}");
    }

    /// Windows: with the HEIF extension present the fixture decodes to its
    /// real pixels; without it the decoder reports Unavailable (and the app
    /// shows the "install HEIF Image Extensions" message) instead of failing
    /// some other way.
    #[test]
    fn heic_fixture_decodes_or_reports_missing_codec() {
        let path = fixture("sample.heic");
        assert!(path.exists());
        match decode_special(&path, None) {
            Some(Special::Frame(img)) => {
                let (w, h) = img.dimensions();
                assert_eq!(w.max(h), 96, "unexpected size {w}x{h}");
                assert_eq!(w.min(h), 54, "unexpected size {w}x{h}");
            }
            Some(Special::Unavailable) => {
                if cfg!(windows) {
                    eprintln!("HEIF codec not installed on this machine; decoder installed = {}", heif_decoder_installed());
                }
            }
            None => panic!("HEIC must be handled by the media module"),
        }
    }

    #[cfg(windows)]
    #[test]
    fn shell_metadata_never_panics_on_heic() {
        // The property handler for HEIC comes with the Store extension, so
        // only check the call is safe; values are verified by the EXIF test.
        let _ = shell_photo_metadata(fixture("sample.heic"));
        let _ = shell_photo_metadata("C:/definitely/not/here.heic");
    }
}
