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

/// Returns a decoded frame for HEIF stills and videos, `None` for every
/// other file type (those go through the regular `image` crate path).
/// `max_dim` lets ffmpeg/Windows scale down while decoding.
pub fn decode_special<P: AsRef<Path>>(path: P, max_dim: Option<u32>) -> Option<DynamicImage> {
    let path = path.as_ref();
    if is_heif(path) {
        return decode_heif(path, max_dim);
    }
    if is_video(path) {
        return Some(decode_video_frame(path, max_dim).unwrap_or_else(video_placeholder));
    }
    None
}

fn decode_heif(path: &Path, max_dim: Option<u32>) -> Option<DynamicImage> {
    #[cfg(windows)]
    {
        if let Some(img) = win::wic_decode(path) {
            return Some(img);
        }
    }
    if let Some(img) = ffmpeg_frame(path, max_dim, false) {
        return Some(img);
    }
    #[cfg(windows)]
    {
        if let Some(img) = win::shell_thumbnail(path, max_dim.unwrap_or(1920)) {
            return Some(img);
        }
    }
    None
}

fn decode_video_frame(path: &Path, max_dim: Option<u32>) -> Option<DynamicImage> {
    if let Some(img) = ffmpeg_frame(path, max_dim, true) {
        return Some(img);
    }
    #[cfg(windows)]
    {
        if let Some(img) = win::shell_thumbnail(path, max_dim.unwrap_or(1920)) {
            return Some(img);
        }
    }
    None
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

/// Grabs one frame as PNG through a pipe. For videos it seeks ~1s in (the
/// very first frame is often black) and retries at 0 for shorter clips.
/// ffmpeg applies the phone's rotation metadata automatically.
fn ffmpeg_frame(path: &Path, max_dim: Option<u32>, is_video: bool) -> Option<DynamicImage> {
    let bin = find_ffmpeg()?;
    let seeks: &[&str] = if is_video { &["1", "0"] } else { &["0"] };
    for seek in seeks {
        let mut cmd = ffmpeg_command(bin);
        cmd.args(["-v", "error", "-nostdin"]);
        if is_video && *seek != "0" {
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

// ---------------------------------------------------------------------------
// Placeholder
// ---------------------------------------------------------------------------

/// A dark 16:9 card with a "play" triangle, used when no frame can be
/// extracted (no ffmpeg and no Windows thumbnail handler for the codec).
pub fn video_placeholder() -> DynamicImage {
    let (w, h) = (640u32, 360u32);
    let mut img = RgbImage::from_pixel(w, h, Rgb([24, 24, 32]));
    // Circle + triangle centered.
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let r = 70.0f32;
    for y in 0..h {
        for x in 0..w {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            if dx * dx + dy * dy <= r * r {
                img.put_pixel(x, y, Rgb([56, 56, 72]));
            }
            // Triangle pointing right: x in [cx-25, cx+35], |dy| <= (cx+35-x)*0.58
            let tx = x as f32;
            if tx >= cx - 25.0 && tx <= cx + 35.0 && dy.abs() <= (cx + 35.0 - tx) * 0.58 {
                img.put_pixel(x, y, Rgb([220, 220, 230]));
            }
        }
    }
    DynamicImage::ImageRgb8(img)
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
    use windows::Win32::Foundation::{GENERIC_READ, SIZE};
    use windows::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
    };
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICImagingFactory,
        WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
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
            // S_OK / S_FALSE => we own a reference; RPC_E_CHANGED_MODE =>
            // the thread already has an apartment, which works as well.
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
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
            for px in buf.chunks_exact_mut(4) {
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

    #[test]
    fn non_special_files_are_left_to_the_image_crate() {
        assert!(decode_special("/x/a.jpg", Some(100)).is_none());
        assert!(decode_special("/x/a.gif", Some(100)).is_none());
    }

    #[test]
    fn unreadable_video_still_yields_a_placeholder() {
        let img = decode_special("/definitely/not/here.mp4", Some(200)).unwrap();
        assert_eq!(img.dimensions(), (640, 360));
    }
}
