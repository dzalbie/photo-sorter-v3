use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::fs;
use serde::{Serialize, Deserialize};
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::constants;

const HEX: &[u8; 16] = b"0123456789abcdef";

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xf) as usize] as char);
    }
    out
}

/// Hex sha1 of the whole file, streamed (never loads a multi-GB file into
/// memory); empty string on read failure (never blocks a move).
fn sha1_of(path: &Path) -> String {
    use sha1::{Digest, Sha1};
    use std::io::Read;
    let Ok(mut file) = fs::File::open(path) else { return String::new() };
    let mut hasher = Sha1::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hasher.update(&buf[..n]),
            Err(_) => return String::new(),
        }
    }
    hex(&hasher.finalize())
}

/// Prefix marking a sampled fingerprint in the checkpoint's `sha1` field.
const FAST_PREFIX: &str = "fast1:";
/// Bytes hashed from each end of a video for the sampled fingerprint.
const FAST_SAMPLE: u64 = 4 << 20;

/// Videos are often several GB, and hashing all of them made export crawl.
/// Their fingerprint is sha1(size || first 4 MiB || last 4 MiB), stored as
/// "fast1:<hex>". It still catches truncation, re-encoding and edits to the
/// container header/index; a change that only touches the middle of the
/// file and keeps its size is not detected (documented trade-off).
fn fast_fingerprint(path: &Path) -> String {
    use sha1::{Digest, Sha1};
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = fs::File::open(path) else { return String::new() };
    let Ok(len) = file.metadata().map(|m| m.len()) else { return String::new() };
    let mut hasher = Sha1::new();
    hasher.update(len.to_le_bytes());
    let mut read_span = |file: &mut fs::File, start: u64, n: u64| -> bool {
        let mut buf = vec![0u8; n as usize];
        file.seek(SeekFrom::Start(start)).is_ok() && file.read_exact(&mut buf).is_ok() && {
            hasher.update(&buf);
            true
        }
    };
    let head = len.min(FAST_SAMPLE);
    if !read_span(&mut file, 0, head) {
        return String::new();
    }
    if len > FAST_SAMPLE {
        let tail_start = len.saturating_sub(FAST_SAMPLE).max(head);
        if !read_span(&mut file, tail_start, len - tail_start) {
            return String::new();
        }
    }
    format!("{FAST_PREFIX}{}", hex(&hasher.finalize()))
}

/// Integrity fingerprint recorded at export time.
fn fingerprint(path: &Path) -> String {
    if constants::is_video(path) { fast_fingerprint(path) } else { sha1_of(path) }
}

/// Re-computes a recorded fingerprint with the same method it was made
/// with (old checkpoints hold plain full-file sha1s).
fn matches_fingerprint(path: &Path, recorded: &str) -> bool {
    if recorded.starts_with(FAST_PREFIX) {
        fast_fingerprint(path) == recorded
    } else {
        sha1_of(path) == recorded
    }
}

/// Move `src` to `dst`: rename, else copy + delete (cross-volume). Windows
/// refuses to move a file that another handle still has open (a video the
/// viewer was just playing, an antivirus scan), so retry briefly before
/// giving up. A half-done copy is removed so nothing is duplicated.
fn move_file(src: &Path, dst: &Path) -> bool {
    const ATTEMPTS: u32 = 5;
    for attempt in 0..ATTEMPTS {
        if fs::rename(src, dst).is_ok() {
            return true;
        }
        // `dst` never existed before (see unique_target), so removing it
        // after a failed or partial copy can't destroy anything else.
        match fs::copy(src, dst) {
            Ok(_) if fs::remove_file(src).is_ok() => return true,
            _ => { let _ = fs::remove_file(dst); }
        }
        if attempt + 1 < ATTEMPTS {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }
    false
}

/// If the export target already exists, pick "name (1).ext", "name (2).ext"...
/// Never overwrite an existing file: the whole point of the checkpoint is
/// that export is reversible, and clobbering destroys unrelated data.
fn unique_target(path: PathBuf) -> PathBuf {
    if !path.exists() {
        return path;
    }
    let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("file").to_string();
    let ext = path.extension().and_then(|s| s.to_str()).map(|e| format!(".{}", e)).unwrap_or_default();
    let mut n = 1u32;
    loop {
        let cand = dir.join(format!("{} ({}){}", stem, n, ext));
        if !cand.exists() {
            return cand;
        }
        n += 1;
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Operation {
    pub original_path: String,
    pub exported_path: String,
    pub category: String,
    pub status: String,
    pub size: u64,
    pub sha1: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Checkpoint {
    pub version: String,
    pub root: String,
    pub created_by: String,
    pub created_at: String,
    pub created_folders: Vec<String>,
    pub operations: Vec<Operation>,
}

impl AppState {
    pub fn create_checkpoint(&self, created_folders: Vec<String>, operations: Vec<Operation>) -> AppResult<()> {
        let root_str = self.root_folder();
        if root_str.is_empty() {
            return Err(AppError::msg("No active folder."));
        }
        let cp_path = Path::new(&root_str).join(".photosorter_checkpoint.json");
        let mut cp_data = Checkpoint {
            version: "2.0".to_string(),
            root: root_str.clone(),
            created_by: "PhotoSorterV3".to_string(),
            created_at: chrono::Local::now().to_rfc3339(),
            created_folders,
            operations,
        };
        if cp_path.exists() {
            if let Ok(content) = fs::read_to_string(&cp_path) {
                if let Ok(existing) = serde_json::from_str::<Checkpoint>(&content) {
                    if existing.version == "2.0" {
                        for f in existing.created_folders {
                            if !cp_data.created_folders.contains(&f) {
                                cp_data.created_folders.push(f);
                            }
                        }
                        let mut op_map: HashMap<String, Operation> = cp_data.operations.iter().cloned().map(|o| (o.original_path.clone(), o)).collect();
                        for op in existing.operations { op_map.entry(op.original_path.clone()).or_insert(op); }
                        cp_data.operations = op_map.into_values().collect();
                    }
                }
            }
        }
        let json_str = serde_json::to_string_pretty(&cp_data)?;
        let tmp_path = cp_path.with_extension("json.tmp");
        fs::write(&tmp_path, json_str)?;
        fs::rename(tmp_path, cp_path)?;
        Ok(())
    }

    pub fn restore_checkpoint(&self) -> AppResult<i32> {
        let root_str = self.root_folder();
        if root_str.is_empty() { return Err(AppError::msg("No active folder.")); }
        let cp_path = Path::new(&root_str).join(".photosorter_checkpoint.json");
        if !cp_path.exists() { return Err(AppError::msg("No checkpoint file found.")); }
        let content = fs::read_to_string(&cp_path)?;
        let cp_data: Checkpoint = serde_json::from_str(&content)?;
        let mut restored = 0;
        if cp_data.version == "2.0" {
            for op in &cp_data.operations {
                let orig = Path::new(&op.original_path);
                let exp = Path::new(&op.exported_path);
                if exp.exists() {
                    // Never clobber whatever sits at the original path: if the
                    // user put a new file there after exporting, skip instead
                    // of silently destroying it.
                    if orig.exists() { continue; }
                    // Integrity gate (docs/checkpoint.md promised this for
                    // real now): a recorded sha1 that no longer matches the
                    // exported file means something touched it post-export.
                    // Leave it where it is rather than restoring corrupt data.
                    if !op.sha1.is_empty() && !matches_fingerprint(exp, &op.sha1) { continue; }
                    let parent = orig.parent().unwrap();
                    fs::create_dir_all(parent).unwrap_or(());
                    if fs::rename(exp, orig).is_ok() { restored += 1; }
                }
            }
        } else { return Err(AppError::msg("Unsupported checkpoint version. Must be 2.0")); }
        let mut folders = cp_data.created_folders.clone();
        folders.sort_by_key(|b| std::cmp::Reverse(b.len()));
        for folder in folders {
            let fpath = Path::new(&root_str).join(&folder);
            if fpath.exists() && fpath.is_dir() {
                if let Ok(entries) = fs::read_dir(&fpath) {
                    if entries.count() == 0 { fs::remove_dir(&fpath).unwrap_or(()); }
                }
            }
        }
        if let Some((db, pid)) = self.db_and_pid() {
            db.clear_ratings(pid).unwrap_or(());
        }
        Ok(restored)
    }

    pub fn finish_sorting(&self) -> AppResult<(usize, HashMap<String, usize>)> {
        let results_map = self.get_ratings();
        if results_map.is_empty() { return Err(AppError::msg("No images have been rated yet.")); }
        let root_str = self.root_folder();
        let root = Path::new(&root_str);
        let mut moved_count = 0;
        let mut newly_created = Vec::new();
        let mut operations = Vec::new();
        let mut summary = HashMap::new();
        let cats = self.get_categories().unwrap_or_default();
        let cat_folder_map: HashMap<String, String> = cats.iter().map(|c| (c.key_name.clone(), c.folder_name.clone())).collect();
        for cat in &cats {
            summary.insert(cat.folder_name.clone(), 0);
        }
        if summary.is_empty() {
            for &cat in &constants::CATEGORIES {
                summary.insert(cat.to_string(), 0);
            }
        }
        for (path_str, category) in results_map {
            let path = Path::new(&path_str);
            if !path.exists() { continue; }
            let rel_path = match path.strip_prefix(root) { Ok(r) => r, Err(_) => continue };
            let folder_name = cat_folder_map.get(&category).cloned().unwrap_or_else(|| category.to_uppercase());
            let target_path = root.join(&folder_name).join(rel_path);
            let target_dir = target_path.parent().unwrap();
            if !target_dir.exists() {
                fs::create_dir_all(target_dir)?;
                let rel_target_dir = target_dir.strip_prefix(root).unwrap();
                let mut accum = PathBuf::new();
                for comp in rel_target_dir.components() {
                    accum.push(comp);
                    let folder_rel = accum.to_string_lossy().into_owned();
                    if !newly_created.contains(&folder_rel) { newly_created.push(folder_rel); }
                }
            }
            let size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            let sha1 = fingerprint(path); // before the move, while the source is in place
            let target_path = unique_target(target_path);
            let move_ok = move_file(path, &target_path);
            if move_ok {
                moved_count += 1;
                *summary.entry(folder_name.clone()).or_insert(0) += 1;
                operations.push(Operation {
                    original_path: path_str.clone(),
                    exported_path: target_path.to_string_lossy().into_owned(),
                    category: folder_name,
                    status: "completed".to_string(),
                    size,
                    sha1,
                });
            }
        }
        self.create_checkpoint(newly_created, operations)?;
        if let Some((db, pid)) = self.db_and_pid() {
            db.clear_ratings(pid).unwrap_or(());
        }
        self.reset();
        Ok((moved_count, summary))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::test_util::{cleanup, norm_path, project_with_files};

    fn read(p: &Path) -> Vec<u8> {
        fs::read(p).unwrap()
    }

    #[test]
    fn video_export_uses_fast_fingerprint_and_restores() {
        // 9 MiB "video": bigger than both 4 MiB samples, so head + tail apply.
        let big: Vec<u8> = (0..9u32 << 20).map(|i| (i % 251) as u8).collect();
        let (state, root) = project_with_files(&[("clip.mp4", &big), ("a.jpg", b"AAA")]);
        let clip = norm_path(&root.join("clip.mp4"));
        let a = norm_path(&root.join("a.jpg"));
        state.rate_image(&clip, Some("GOOD")).unwrap();
        state.rate_image(&a, Some("BAD")).unwrap();
        state.finish_sorting().unwrap();

        let cp: Checkpoint = serde_json::from_str(
            &fs::read_to_string(root.join(".photosorter_checkpoint.json")).unwrap(),
        ).unwrap();
        let op = |name: &str| cp.operations.iter().find(|o| o.original_path.ends_with(name)).unwrap().clone();
        assert!(op("clip.mp4").sha1.starts_with(FAST_PREFIX), "video uses sampled fingerprint");
        assert_eq!(op("a.jpg").sha1.len(), 40, "photos keep the full sha1");

        state.set_root_folder(&root.to_string_lossy());
        assert_eq!(state.restore_checkpoint().unwrap(), 2);
        assert_eq!(read(&root.join("clip.mp4")), big);
        cleanup(&root);
    }

    #[test]
    fn fast_fingerprint_detects_head_tail_and_size_changes() {
        let (_state, root) = project_with_files(&[("v.mov", &vec![7u8; 10 << 20])]);
        let p = root.join("v.mov");
        let original = fast_fingerprint(&p);
        assert!(matches_fingerprint(&p, &original));

        let mut bytes = fs::read(&p).unwrap();
        bytes[10] ^= 1; // header edit
        fs::write(&p, &bytes).unwrap();
        assert!(!matches_fingerprint(&p, &original));

        bytes[10] ^= 1;
        bytes.push(0); // size change
        fs::write(&p, &bytes).unwrap();
        assert!(!matches_fingerprint(&p, &original));
        cleanup(&root);
    }

    #[test]
    fn move_file_moves_and_never_leaves_a_copy_on_failure() {
        let (_state, root) = project_with_files(&[("m.mov", b"MOVIE")]);
        let src = root.join("m.mov");
        let dst = root.join("GOOD_m.mov");
        assert!(move_file(&src, &dst));
        assert!(!src.exists());
        assert_eq!(read(&dst), b"MOVIE");
        // Missing source: fails without creating the target.
        let ghost_dst = root.join("ghost_out.mov");
        assert!(!move_file(&root.join("ghost.mov"), &ghost_dst));
        assert!(!ghost_dst.exists());
        cleanup(&root);
    }

    #[test]
    fn legacy_full_sha1_checkpoints_still_verify() {
        let (_state, root) = project_with_files(&[("old.mp4", b"legacy bytes")]);
        let p = root.join("old.mp4");
        // sha1("legacy bytes") as an old checkpoint would have stored it.
        let legacy = sha1_of(&p);
        assert_eq!(legacy.len(), 40);
        assert!(matches_fingerprint(&p, &legacy));
        cleanup(&root);
    }

    #[test]
    fn finish_sorting_moves_rated_into_category_folders() {
        let (state, root) = project_with_files(&[("a.jpg", b"AAA"), ("b.jpg", b"BBB")]);
        let a = norm_path(&root.join("a.jpg"));
        let b = norm_path(&root.join("b.jpg"));
        state.rate_image(&a, Some("good")).unwrap();
        state.rate_image(&b, Some("bad")).unwrap();

        let (moved, summary) = state.finish_sorting().unwrap();
        assert_eq!(moved, 2);
        assert_eq!(*summary.get("GOOD").unwrap(), 1);
        assert_eq!(*summary.get("BAD").unwrap(), 1);
        assert_eq!(read(&root.join("GOOD/a.jpg")), b"AAA");
        assert_eq!(read(&root.join("BAD/b.jpg")), b"BBB");
        assert!(!root.join("a.jpg").exists());
        cleanup(&root);
    }

    #[test]
    fn finish_sorting_never_clobbers_existing_target() {
        // A GOOD/a.jpg already exists (from a prior export). Exporting a new
        // a.jpg must NOT overwrite it: the old file is someone's keeper.
        let (state, root) = project_with_files(&[("a.jpg", b"NEW")]);
        fs::create_dir_all(root.join("GOOD")).unwrap();
        fs::write(root.join("GOOD/a.jpg"), b"OLD").unwrap();
        let a = norm_path(&root.join("a.jpg"));
        state.rate_image(&a, Some("good")).unwrap();

        let (moved, _) = state.finish_sorting().unwrap();
        assert_eq!(moved, 1);
        assert_eq!(read(&root.join("GOOD/a.jpg")), b"OLD"); // untouched
        assert!(root.join("GOOD/a (1).jpg").exists()); // new one relocated
        cleanup(&root);
    }

    #[test]
    fn finish_sorting_errors_when_nothing_rated() {
        let (state, root) = project_with_files(&[("a.jpg", b"AAA")]);
        assert!(state.finish_sorting().is_err());
        cleanup(&root);
    }

    #[test]
    fn restore_reverses_a_full_export() {
        let (state, root) = project_with_files(&[("a.jpg", b"AAA"), ("sub/b.jpg", b"BBB")]);
        let a = norm_path(&root.join("a.jpg"));
        let b = norm_path(&root.join("sub/b.jpg"));
        state.rate_image(&a, Some("good")).unwrap();
        state.rate_image(&b, Some("ok")).unwrap();
        state.finish_sorting().unwrap();
        assert!(!root.join("a.jpg").exists());
        // finish_sorting resets state; reopening the folder is what the UI does
        state.set_root_folder(&root.to_string_lossy());

        let restored = state.restore_checkpoint().unwrap();
        assert_eq!(restored, 2);
        assert_eq!(read(&root.join("a.jpg")), b"AAA");
        assert_eq!(read(&root.join("sub/b.jpg")), b"BBB");
        cleanup(&root);
    }

    #[test]
    fn restore_does_not_clobber_a_file_placed_at_the_original_path() {
        // After export, the user drops a fresh file where the old one lived.
        // Restore must skip that op rather than silently overwrite it.
        let (state, root) = project_with_files(&[("a.jpg", b"ORIGINAL")]);
        let a = norm_path(&root.join("a.jpg"));
        state.rate_image(&a, Some("good")).unwrap();
        state.finish_sorting().unwrap();
        fs::write(root.join("a.jpg"), b"USER_NEW").unwrap();
        state.set_root_folder(&root.to_string_lossy());

        let restored = state.restore_checkpoint().unwrap();
        assert_eq!(restored, 0); // skipped, not clobbered
        assert_eq!(read(&root.join("a.jpg")), b"USER_NEW");
        assert!(root.join("GOOD/a.jpg").exists()); // exported copy still there
        cleanup(&root);
    }

    #[test]
    fn restore_skips_files_tampered_after_export() {
        // sha1 integrity gate: if the exported file changed on disk since
        // finish_sorting, restore must leave it alone instead of putting a
        // corrupted file back at the original path.
        let (state, root) = project_with_files(&[("a.jpg", b"AAA"), ("b.jpg", b"BBB")]);
        let a = norm_path(&root.join("a.jpg"));
        let b = norm_path(&root.join("b.jpg"));
        state.rate_image(&a, Some("good")).unwrap();
        state.rate_image(&b, Some("good")).unwrap();
        state.finish_sorting().unwrap();
        fs::write(root.join("GOOD/a.jpg"), b"CORRUPTED").unwrap();
        state.set_root_folder(&root.to_string_lossy());

        let restored = state.restore_checkpoint().unwrap();
        assert_eq!(restored, 1, "only the untouched b.jpg comes back");
        assert!(!root.join("a.jpg").exists());
        assert_eq!(read(&root.join("b.jpg")), b"BBB");
        cleanup(&root);
    }

    #[test]
    fn restore_rejects_unknown_checkpoint_version() {
        let (state, root) = project_with_files(&[("a.jpg", b"AAA")]);
        fs::write(
            root.join(".photosorter_checkpoint.json"),
            r#"{"version":"9.9","root":"","created_by":"","created_at":"","created_folders":[],"operations":[]}"#,
        )
        .unwrap();
        assert!(state.restore_checkpoint().is_err());
        cleanup(&root);
    }

    #[test]
    fn unique_target_leaves_free_paths_alone() {
        let (_state, root) = project_with_files(&[("x.jpg", b"X")]);
        let free = root.join("y.jpg");
        assert_eq!(unique_target(free.clone()), free);
        let taken = root.join("x.jpg");
        assert_eq!(unique_target(taken.clone()), root.join("x (1).jpg"));
        cleanup(&root);
    }
}
