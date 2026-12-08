/*
 * PHOTO SORTER V3 — Global Backend Constants & Configurations
 */

pub const CATEGORY_BAD: &str = "BAD";
pub const CATEGORY_OK: &str = "OK";
pub const CATEGORY_GOOD: &str = "GOOD";
pub const CATEGORIES: [&str; 3] = [CATEGORY_BAD, CATEGORY_OK, CATEGORY_GOOD];

/// Camera RAW containers: previews come from the embedded JPEG.
pub const RAW_EXTENSIONS: [&str; 8] = ["nef", "cr2", "arw", "dng", "cr3", "orf", "rw2", "pef"];

/// HEIF stills (iPhone photos). Decoded via Windows WIC or ffmpeg.
pub const HEIF_EXTENSIONS: [&str; 2] = ["heic", "heif"];

/// Video files. Thumbnails/previews are a single extracted frame; the
/// viewer plays the file itself.
pub const VIDEO_EXTENSIONS: [&str; 4] = ["mp4", "mov", "m4v", "hevc"];

pub const SUPPORTED_EXTENSIONS: [&str; 19] = [
    "jpg", "jpeg", "png", "webp", "gif",
    "heic", "heif",
    "nef", "cr2", "arw", "dng", "cr3", "orf", "rw2", "pef",
    "mp4", "mov", "m4v", "hevc",
];

fn ext_of(path: &std::path::Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase()
}

pub fn is_raw<P: AsRef<std::path::Path>>(path: P) -> bool {
    RAW_EXTENSIONS.contains(&ext_of(path.as_ref()).as_str())
}

pub fn is_heif<P: AsRef<std::path::Path>>(path: P) -> bool {
    HEIF_EXTENSIONS.contains(&ext_of(path.as_ref()).as_str())
}

pub fn is_video<P: AsRef<std::path::Path>>(path: P) -> bool {
    VIDEO_EXTENSIONS.contains(&ext_of(path.as_ref()).as_str())
}

/// Media kind sent to the frontend with every record: "video" or "image".
pub fn media_type<P: AsRef<std::path::Path>>(path: P) -> &'static str {
    if is_video(path) { "video" } else { "image" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_type_tags_videos_and_images() {
        for p in ["a.mp4", "B.MOV", "c.m4v", "d.hevc"] {
            assert_eq!(media_type(p), "video", "{p}");
        }
        for p in ["a.gif", "b.GIF", "c.heic", "d.jpg", "e.png", "f.nef"] {
            assert_eq!(media_type(p), "image", "{p}");
        }
    }

    #[test]
    fn gif_and_video_extensions_are_scanned() {
        for ext in ["gif", "mp4", "mov", "m4v"] {
            assert!(SUPPORTED_EXTENSIONS.contains(&ext), "{ext}");
        }
    }

    #[test]
    fn classifies_media_case_insensitively() {
        assert!(is_video("C:/clips/A.MP4"));
        assert!(is_video("/x/y.mov"));
        assert!(is_video("/x/raw.hevc"));
        assert!(is_heif("/x/IMG_0001.HEIC"));
        assert!(is_raw("/x/a.NEF"));
        assert!(!is_video("/x/a.jpg"));
        assert!(!is_heif("/x/a.gif"));
        for ext in VIDEO_EXTENSIONS.iter().chain(HEIF_EXTENSIONS.iter()).chain(RAW_EXTENSIONS.iter()) {
            assert!(SUPPORTED_EXTENSIONS.contains(ext), "{ext} missing from SUPPORTED_EXTENSIONS");
        }
        assert!(SUPPORTED_EXTENSIONS.contains(&"gif"));
    }
}
