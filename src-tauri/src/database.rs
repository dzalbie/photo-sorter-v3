use rusqlite::{params, Connection, Result};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use serde::{Serialize, Deserialize};

const SCHEMA_VERSION: i32 = 6;

const SCHEMA_SQL: &str = "
CREATE TABLE IF NOT EXISTS schema_version (
    version INTEGER PRIMARY KEY
);

CREATE TABLE IF NOT EXISTS projects (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    root_path TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS images (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id INTEGER NOT NULL,
    path TEXT NOT NULL,
    filename TEXT NOT NULL,
    rating TEXT,
    pick INTEGER DEFAULT 0,
    rotation INTEGER DEFAULT 0,
    blur_score REAL DEFAULT 0.0,
    star_rating INTEGER DEFAULT 0,
    iso INTEGER,
    aperture TEXT,
    shutter_speed TEXT,
    focal_length TEXT,
    lens TEXT,
    camera_model TEXT,
    date_taken TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE,
    UNIQUE(project_id, path)
);

CREATE TABLE IF NOT EXISTS thumbnail_cache (
    image_id INTEGER PRIMARY KEY,
    jpeg_blob BLOB NOT NULL,
    FOREIGN KEY (image_id) REFERENCES images(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS categories (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    key_name TEXT NOT NULL UNIQUE,
    label TEXT NOT NULL,
    folder_name TEXT NOT NULL,
    shortcut_key TEXT,
    flash_color TEXT NOT NULL,
    sort_order INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS keybindings (
    action_name TEXT PRIMARY KEY,
    shortcut_key TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS hud_items (
    action_name TEXT PRIMARY KEY,
    visible INTEGER DEFAULT 1,
    sort_order INTEGER NOT NULL,
    group_name TEXT
);

CREATE INDEX IF NOT EXISTS idx_images_project ON images(project_id);
CREATE INDEX IF NOT EXISTS idx_images_rating ON images(rating);
CREATE INDEX IF NOT EXISTS idx_images_path ON images(path);
CREATE INDEX IF NOT EXISTS idx_images_date ON images(date_taken);
";

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Project {
    pub id: i64,
    pub name: String,
    pub root_path: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ImageRecord {
    pub id: i64,
    pub project_id: i64,
    pub path: String,
    pub filename: String,
    pub rating: Option<String>,
    pub pick: i32,
    pub rotation: i32,
    pub blur_score: f64,
    pub star_rating: i32,
    pub iso: Option<i32>,
    pub aperture: Option<String>,
    pub shutter_speed: Option<String>,
    pub focal_length: Option<String>,
    pub lens: Option<String>,
    pub camera_model: Option<String>,
    pub date_taken: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    /// "image" | "video", derived from the extension (not a DB column).
    #[serde(default)]
    pub media_type: String,
    /// Video length in seconds when Windows metadata has it (not a DB column).
    #[serde(default)]
    pub duration_secs: Option<f64>,
}

/// Explicit column list + named mapping: positional row.get(0..21) silently
/// broke whenever the schema changed (structural bug #16).
const IMAGE_COLS: &str = "id, project_id, path, filename, rating, pick, \
rotation, blur_score, star_rating, iso, aperture, shutter_speed, \
focal_length, lens, camera_model, date_taken, created_at, updated_at";

fn map_image_row(row: &rusqlite::Row) -> Result<ImageRecord> {
    let path: String = row.get("path")?;
    Ok(ImageRecord {
        media_type: crate::constants::media_type(&path).to_string(),
        duration_secs: None,
        id: row.get("id")?,
        project_id: row.get("project_id")?,
        path,
        filename: row.get("filename")?,
        rating: row.get("rating")?,
        pick: row.get("pick")?,
        rotation: row.get("rotation")?,
        blur_score: row.get("blur_score")?,
        star_rating: row.get("star_rating")?,
        iso: row.get("iso")?,
        aperture: row.get("aperture")?,
        shutter_speed: row.get("shutter_speed")?,
        focal_length: row.get("focal_length")?,
        lens: row.get("lens")?,
        camera_model: row.get("camera_model")?,
        date_taken: row.get("date_taken")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct DateRecord {
    pub year: String,
    pub month: String,
    pub day: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct CategoryRecord {
    pub id: i64,
    pub key_name: String,
    pub label: String,
    pub folder_name: String,
    pub shortcut_key: Option<String>,
    pub flash_color: String,
    pub sort_order: i32,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct KeybindingRecord {
    pub action_name: String,
    pub shortcut_key: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct HudItemRecord {
    pub action_name: String,
    pub visible: i32,
    pub sort_order: i32,
    pub group_name: Option<String>,
}


pub struct PhotoDatabase {
    conn: Mutex<Connection>,
    path: PathBuf,
}

impl PhotoDatabase {
    pub fn new<P: AsRef<Path>>(db_path: P) -> Result<Self> {
        let parent = db_path.as_ref().parent().unwrap();
        std::fs::create_dir_all(parent).unwrap_or(());
        
        let db_path = db_path.as_ref().to_path_buf();
        let conn = Connection::open(&db_path)?;
        
        // WAL mode for parallel speed; busy_timeout so a second connection
        // (e.g. the thumbnail batch writer, KB bug #6) waits out the rare
        // writer-writer conflict inside SQLite instead of failing busy.
        conn.execute_batch("
            PRAGMA journal_mode=WAL;
            PRAGMA foreign_keys=ON;
            PRAGMA busy_timeout=5000;
        ")?;
        
        let db = PhotoDatabase {
            conn: Mutex::new(conn),
            path: db_path,
        };
        db.init_db()?;
        Ok(db)
    }

    /// File this database is backed by (for opening a second connection).
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn init_db(&self) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute_batch(SCHEMA_SQL)?;
        
        let current_ver: i32 = conn
            .query_row(
                "SELECT MAX(version) FROM schema_version",
                [],
                |row| row.get(0),
            )
            .unwrap_or(0);
            
        // Proactive self-healing: seed default tables if they are empty
        let cat_count: i64 = conn.query_row("SELECT COUNT(*) FROM categories", [], |r| r.get(0)).unwrap_or(0);
        if cat_count == 0 {
            let default_cats = vec![
                ("bad", "Bad", "BAD", "1", "rgba(239, 68, 68, 0.4)", 1),
                ("ok", "Ok", "OK", "2", "rgba(245, 158, 11, 0.4)", 2),
                ("good", "Good", "GOOD", "3", "rgba(16, 185, 129, 0.4)", 3),
            ];
            for (key, label, folder, shortcut, flash, sort_order) in default_cats {
                conn.execute(
                    "INSERT OR IGNORE INTO categories (key_name, label, folder_name, shortcut_key, flash_color, sort_order) VALUES (?, ?, ?, ?, ?, ?)",
                    params![key, label, folder, shortcut, flash, sort_order],
                )?;
            }
        }

        let bind_count: i64 = conn.query_row("SELECT COUNT(*) FROM keybindings", [], |r| r.get(0)).unwrap_or(0);
        if bind_count == 0 {
            let default_binds = vec![
                ("prev_image", "P"),
                ("next_image", "N"),
                ("toggle_pick", " "),
                ("undo", "Ctrl+Z"),
                ("unrate", "0"),
                ("rot_cw", "ArrowUp"),
                ("rot_ccw", "ArrowDown"),
                ("compare", "C"),
                ("fullscreen", "F"),
                ("hud", "H"),
                ("info", "I"),
                ("toast", "T"),
                ("filter", "U"),
                ("home", "Home"),
                ("end", "End"),
                ("jump", "Ctrl+G"),
                ("menu", "Escape"),
                ("export", "Enter"),
                ("delete", "Delete"),
            ];
            for (action, shortcut) in default_binds {
                conn.execute(
                    "INSERT OR IGNORE INTO keybindings (action_name, shortcut_key) VALUES (?, ?)",
                    params![action, shortcut],
                )?;
            }
        }

        let hud_count: i64 = conn.query_row("SELECT COUNT(*) FROM hud_items", [], |r| r.get(0)).unwrap_or(0);
        if hud_count == 0 {
            let default_hud = vec![
                ("prev_image", 1, 1, "Navigation"),
                ("next_image", 1, 2, "Navigation"),
                ("toggle_pick", 1, 3, "Actions"),
                ("undo", 1, 4, "Actions"),
                ("unrate", 1, 5, "Actions"),
                ("rot_cw", 1, 6, "Transforms"),
                ("rot_ccw", 1, 7, "Transforms"),
                ("compare", 1, 8, "Modes"),
                ("fullscreen", 1, 9, "Modes"),
                ("hud", 1, 10, "Interface"),
                ("info", 1, 11, "Interface"),
                ("toast", 1, 12, "Interface"),
                ("filter", 1, 13, "Interface"),
                ("export", 1, 14, "System"),
                ("delete", 1, 15, "System"),
            ];
            for (action, visible, order, group) in default_hud {
                conn.execute(
                    "INSERT OR IGNORE INTO hud_items (action_name, visible, sort_order, group_name) VALUES (?, ?, ?, ?)",
                    params![action, visible, order, group],
                )?;
            }
        }

        // Versioned migrations (KB bug #20: SCHEMA_VERSION was decorative).
        // v4 -> v5: hud_widgets was a dead feature (no frontend caller) and
        // file_size/file_hash/width/height were never written. SQLite drops
        // are irreversible, so this only runs once per DB (guarded by version).
        if current_ver < 5 {
            if current_ver > 0 {
                conn.execute_batch("DROP TABLE IF EXISTS hud_widgets;")?;
                // Pre-v4 databases may lack some columns: tolerate "no such
                // column" per statement instead of aborting the migration.
                for col in ["file_size", "file_hash", "width", "height"] {
                    let _ = conn.execute(&format!("ALTER TABLE images DROP COLUMN {}", col), []);
                }
            }
            conn.execute(
                "INSERT OR REPLACE INTO schema_version (version) VALUES (?)",
                params![SCHEMA_VERSION],
            )?;
        }
        // v5 -> v6: the first HEIC build stored the EXIF orientation as the
        // viewer rotation, but Windows' HEIF decoder already returns upright
        // pixels, so those photos showed rotated twice. Reset them once.
        if current_ver < 6 {
            if current_ver > 0 {
                conn.execute(
                    "UPDATE images SET rotation = 0 \
                     WHERE LOWER(path) LIKE '%.heic' OR LOWER(path) LIKE '%.heif'",
                    [],
                )?;
            }
            conn.execute(
                "INSERT OR REPLACE INTO schema_version (version) VALUES (?)",
                params![SCHEMA_VERSION],
            )?;
        }
        Ok(())
    }

    // --- Projects ---
    pub fn get_or_create_project(&self, root_path: &str) -> Result<i64> {
        let conn = self.conn.lock().unwrap();
        let path_norm = PathBuf::from(root_path).canonicalize().unwrap_or_else(|_| PathBuf::from(root_path));
        let mut root_str = path_norm.to_string_lossy().into_owned();
        // Windows canonicalize returns a verbatim path ("\\?\C:\..."); strip
        // the prefix so project rows share the same plain form as the image
        // paths stored by load_images.
        if let Some(stripped) = root_str.strip_prefix(r"\\?\") {
            root_str = stripped.to_string();
        }
        
        let project_id: Option<i64> = conn
            .query_row(
                "SELECT id FROM projects WHERE root_path = ?",
                params![root_str],
                |row| row.get(0),
            )
            .ok();
            
        if let Some(id) = project_id {
            return Ok(id);
        }
        
        let now = chrono::Local::now().to_rfc3339();
        let name = Path::new(&root_str)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Untitled Project")
            .to_string();
            
        conn.execute(
            "INSERT INTO projects (name, root_path, created_at, updated_at) VALUES (?, ?, ?, ?)",
            params![name, root_str, now, now],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn get_recent_projects(&self) -> Result<Vec<Project>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT * FROM projects ORDER BY updated_at DESC")?;
        let rows = stmt.query_map([], |row| {
            Ok(Project {
                id: row.get(0)?,
                name: row.get(1)?,
                root_path: row.get(2)?,
                created_at: row.get(3)?,
                updated_at: row.get(4)?,
            })
        })?;
        
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    // --- Images ---
    pub fn sync_images(&self, project_id: i64, paths: &[String]) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        
        let now = chrono::Local::now().to_rfc3339();
        
        // Find existing paths in project
        let existing_paths: std::collections::HashSet<String> = tx
            .prepare("SELECT path FROM images WHERE project_id = ?")?
            .query_map(params![project_id], |row| row.get::<_, String>(0))?
            .filter_map(|r| r.ok())
            .collect();
            
        let new_set: std::collections::HashSet<String> = paths.iter().cloned().collect();
        
        // Delete missing files
        for p in &existing_paths {
            if !new_set.contains(p) {
                tx.execute(
                    "DELETE FROM images WHERE project_id = ? AND path = ?",
                    params![project_id, p],
                )?;
            }
        }
        
        // Insert new ones
        {
            let mut insert_stmt = tx.prepare(
                "INSERT OR IGNORE INTO images (project_id, path, filename, created_at, updated_at) VALUES (?, ?, ?, ?, ?)"
            )?;
            
            for p in paths {
                if !existing_paths.contains(p) {
                    let filename = Path::new(p)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("")
                        .to_string();
                    insert_stmt.execute(params![project_id, p, filename, now, now])?;
                }
            }
        }
        
        tx.commit()?;
        Ok(())
    }

    pub fn get_image_by_path(&self, project_id: i64, path: &str) -> Result<Option<ImageRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&format!("SELECT {} FROM images WHERE project_id = ? AND path = ?", IMAGE_COLS))?;
        let record = stmt.query_row(params![project_id, path], map_image_row).ok();
        Ok(record)
    }

    pub fn get_images(&self, project_id: i64) -> Result<Vec<ImageRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&format!("SELECT {} FROM images WHERE project_id = ? ORDER BY filename", IMAGE_COLS))?;
        let rows = stmt.query_map(params![project_id], map_image_row)?;
        
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn set_rating(&self, image_id: i64, rating: Option<&str>) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let now = chrono::Local::now().to_rfc3339();
        conn.execute(
            "UPDATE images SET rating = ?, updated_at = ? WHERE id = ?",
            params![rating, now, image_id],
        )?;
        Ok(())
    }

    pub fn set_pick(&self, image_id: i64, picked: bool) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let now = chrono::Local::now().to_rfc3339();
        conn.execute(
            "UPDATE images SET pick = ?, updated_at = ? WHERE id = ?",
            params![if picked { 1 } else { 0 }, now, image_id],
        )?;
        Ok(())
    }

    pub fn set_star_rating(&self, image_id: i64, stars: i32) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let now = chrono::Local::now().to_rfc3339();
        let stars = stars.clamp(0, 5);
        conn.execute(
            "UPDATE images SET star_rating = ?, updated_at = ? WHERE id = ?",
            params![stars, now, image_id],
        )?;
        Ok(())
    }

    pub fn set_rotation(&self, image_id: i64, rotation: i32) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let now = chrono::Local::now().to_rfc3339();
        conn.execute(
            "UPDATE images SET rotation = ?, updated_at = ? WHERE id = ?",
            params![rotation, now, image_id],
        )?;
        Ok(())
    }

    pub fn set_blur_score(&self, image_id: i64, score: f64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE images SET blur_score = ? WHERE id = ?",
            params![score, image_id],
        )?;
        Ok(())
    }

    pub fn set_exif_data(
        &self,
        image_id: i64,
        iso: Option<i32>,
        aperture: Option<&str>,
        shutter_speed: Option<&str>,
        focal_length: Option<&str>,
        lens: Option<&str>,
        camera_model: Option<&str>,
        date_taken: Option<&str>,
        rotation: Option<i32>,
    ) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let now = chrono::Local::now().to_rfc3339();
        if let Some(rot) = rotation {
            conn.execute(
                "UPDATE images SET 
                    iso = ?, aperture = ?, shutter_speed = ?,
                    focal_length = ?, lens = ?, camera_model = ?,
                    date_taken = ?, rotation = ?, updated_at = ?
                WHERE id = ?",
                params![
                    iso, aperture, shutter_speed,
                    focal_length, lens, camera_model,
                    date_taken, rot, now, image_id
                ],
            )?;
        } else {
            conn.execute(
                "UPDATE images SET 
                    iso = ?, aperture = ?, shutter_speed = ?,
                    focal_length = ?, lens = ?, camera_model = ?,
                    date_taken = ?, updated_at = ?
                WHERE id = ?",
                params![
                    iso, aperture, shutter_speed,
                    focal_length, lens, camera_model,
                    date_taken, now, image_id
                ],
            )?;
        }
        Ok(())
    }

    pub fn get_picked_images(&self, project_id: i64) -> Result<Vec<ImageRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&format!("SELECT {} FROM images WHERE project_id = ? AND pick = 1 ORDER BY filename", IMAGE_COLS))?;
        let rows = stmt.query_map(params![project_id], map_image_row)?;
        
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn get_images_by_date(&self, project_id: i64, date_prefix: &str) -> Result<Vec<ImageRecord>> {
        let conn = self.conn.lock().unwrap();
        let pattern = format!("{}%", date_prefix);
        let mut stmt = conn.prepare(&format!("SELECT {} FROM images WHERE project_id = ? AND date_taken LIKE ? ORDER BY date_taken", IMAGE_COLS))?;
        let rows = stmt.query_map(params![project_id, pattern], map_image_row)?;
        
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn get_date_hierarchy(&self, project_id: i64) -> Result<Vec<DateRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT DISTINCT 
                SUBSTR(date_taken, 1, 4) as year,
                SUBSTR(date_taken, 6, 2) as month,
                SUBSTR(date_taken, 9, 2) as day
             FROM images 
             WHERE project_id = ? AND date_taken IS NOT NULL
             ORDER BY year DESC, month DESC, day DESC"
        )?;
        let rows = stmt.query_map(params![project_id], |row| {
            Ok(DateRecord {
                year: row.get(0)?,
                month: row.get(1)?,
                day: row.get(2)?,
            })
        })?;
        
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn clear_ratings(&self, project_id: i64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let now = chrono::Local::now().to_rfc3339();
        conn.execute(
            "UPDATE images SET rating = NULL, updated_at = ? WHERE project_id = ?",
            params![now, project_id],
        )?;
        Ok(())
    }

    // --- Thumbnail Cache ---
    pub fn save_thumbnail(&self, image_id: i64, jpeg_blob: &[u8]) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO thumbnail_cache (image_id, jpeg_blob) VALUES (?, ?)",
            params![image_id, jpeg_blob],
        )?;
        Ok(())
    }

    pub fn get_thumbnail(&self, image_id: i64) -> Result<Option<Vec<u8>>> {
        let conn = self.conn.lock().unwrap();
        let blob: Option<Vec<u8>> = conn
            .query_row(
                "SELECT jpeg_blob FROM thumbnail_cache WHERE image_id = ?",
                params![image_id],
                |row| row.get(0),
            )
            .ok();
        Ok(blob)
    }

    // --- Categories ---
    pub fn get_categories(&self) -> Result<Vec<CategoryRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT id, key_name, label, folder_name, shortcut_key, flash_color, sort_order FROM categories ORDER BY sort_order")?;
        let rows = stmt.query_map([], |row| {
            Ok(CategoryRecord {
                id: row.get(0)?,
                key_name: row.get(1)?,
                label: row.get(2)?,
                folder_name: row.get(3)?,
                shortcut_key: row.get(4)?,
                flash_color: row.get(5)?,
                sort_order: row.get(6)?,
            })
        })?;
        
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn save_category(&self, cat: CategoryRecord) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        if cat.id > 0 {
            conn.execute(
                "UPDATE categories SET key_name = ?, label = ?, folder_name = ?, shortcut_key = ?, flash_color = ?, sort_order = ? WHERE id = ?",
                params![cat.key_name, cat.label, cat.folder_name, cat.shortcut_key, cat.flash_color, cat.sort_order, cat.id],
            )?;
        } else {
            conn.execute(
                "INSERT INTO categories (key_name, label, folder_name, shortcut_key, flash_color, sort_order) VALUES (?, ?, ?, ?, ?, ?)",
                params![cat.key_name, cat.label, cat.folder_name, cat.shortcut_key, cat.flash_color, cat.sort_order],
            )?;
        }
        Ok(())
    }

    pub fn delete_category(&self, key_name: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM categories WHERE key_name = ?", params![key_name])?;
        // Reset image ratings rated with this key to NULL
        let now = chrono::Local::now().to_rfc3339();
        conn.execute("UPDATE images SET rating = NULL, updated_at = ? WHERE rating = ?", params![now, key_name])?;
        Ok(())
    }

    // --- Keybindings ---
    pub fn get_keybindings(&self) -> Result<Vec<KeybindingRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT action_name, shortcut_key FROM keybindings")?;
        let rows = stmt.query_map([], |row| {
            Ok(KeybindingRecord {
                action_name: row.get(0)?,
                shortcut_key: row.get(1)?,
            })
        })?;
        
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn save_keybinding(&self, bind: KeybindingRecord) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO keybindings (action_name, shortcut_key) VALUES (?, ?)",
            params![bind.action_name, bind.shortcut_key],
        )?;
        Ok(())
    }

    // --- HUD Items ---
    pub fn get_hud_items(&self) -> Result<Vec<HudItemRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT action_name, visible, sort_order, group_name FROM hud_items ORDER BY sort_order")?;
        let rows = stmt.query_map([], |row| {
            Ok(HudItemRecord {
                action_name: row.get(0)?,
                visible: row.get(1)?,
                sort_order: row.get(2)?,
                group_name: row.get(3)?,
            })
        })?;
        
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn save_hud_items(&self, items: Vec<HudItemRecord>) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM hud_items", [])?;
        for item in items {
            tx.execute(
                "INSERT INTO hud_items (action_name, visible, sort_order, group_name) VALUES (?, ?, ?, ?)",
                params![item.action_name, item.visible, item.sort_order, item.group_name],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    // --- Reset Keybindings ---
    pub fn reset_keybindings(&self) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM keybindings", [])?;
        let default_binds = vec![
            ("prev_image", "P"),
            ("next_image", "N"),
            ("toggle_pick", " "),
            ("undo", "Ctrl+Z"),
            ("unrate", "0"),
            ("rot_cw", "ArrowUp"),
            ("rot_ccw", "ArrowDown"),
            ("compare", "C"),
            ("fullscreen", "F"),
            ("hud", "H"),
            ("info", "I"),
            ("toast", "T"),
            ("filter", "U"),
            ("home", "Home"),
            ("end", "End"),
            ("jump", "Ctrl+G"),
            ("menu", "Escape"),
            ("export", "Enter"),
            ("delete", "Delete"),
        ];
        for (action, shortcut) in default_binds {
            conn.execute(
                "INSERT OR REPLACE INTO keybindings (action_name, shortcut_key) VALUES (?, ?)",
                params![action, shortcut],
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    fn setup_db() -> (PhotoDatabase, std::path::PathBuf) {
        let temp_dir = std::env::temp_dir();
        let count = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let db_path = temp_dir.join(format!("test_photosorter_{}_{}.db", std::process::id(), count));
        let _ = std::fs::remove_file(&db_path);
        let db = PhotoDatabase::new(&db_path).unwrap();
        (db, db_path)
    }

    fn seed_image(db: &PhotoDatabase, pid: i64, path: &str) -> ImageRecord {
        db.sync_images(pid, &[path.to_string()]).unwrap();
        db.get_image_by_path(pid, path).unwrap().unwrap()
    }

    #[test]
    fn v6_migration_resets_heif_rotation_once() {
        let (db, db_path) = setup_db();
        let pid = db.get_or_create_project("/test/heic").unwrap();
        db.sync_images(pid, &["/test/heic/IMG_0001.HEIC".to_string(), "/test/heic/b.jpg".to_string()]).unwrap();
        let heic = db.get_image_by_path(pid, "/test/heic/IMG_0001.HEIC").unwrap().unwrap();
        let jpg = db.get_image_by_path(pid, "/test/heic/b.jpg").unwrap().unwrap();
        db.set_rotation(heic.id, 180).unwrap();
        db.set_rotation(jpg.id, 90).unwrap();
        // Pretend the DB was written by the v5 build.
        db.conn.lock().unwrap().execute_batch("DELETE FROM schema_version; INSERT INTO schema_version VALUES (5);").unwrap();
        drop(db);

        let db = PhotoDatabase::new(&db_path).unwrap();
        assert_eq!(db.get_image_by_path(pid, "/test/heic/IMG_0001.HEIC").unwrap().unwrap().rotation, 0);
        assert_eq!(db.get_image_by_path(pid, "/test/heic/b.jpg").unwrap().unwrap().rotation, 90);

        // Later manual rotations survive the next start.
        db.set_rotation(heic.id, 270).unwrap();
        drop(db);
        let db = PhotoDatabase::new(&db_path).unwrap();
        assert_eq!(db.get_image_by_path(pid, "/test/heic/IMG_0001.HEIC").unwrap().unwrap().rotation, 270);
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn second_connection_sees_first_writers() {
        // KB bug #6: the thumbnail batch runs on its own PhotoDatabase
        // handle. Two handles to the same WAL file must share data.
        let (db, db_path) = setup_db();
        let pid = db.get_or_create_project("/test/dual").unwrap();
        db.sync_images(pid, &["/test/dual/a.jpg".to_string()]).unwrap();

        let db2 = PhotoDatabase::new(&db_path).unwrap();
        let imgs = db2.get_images(pid).unwrap();
        assert_eq!(imgs.len(), 1);

        // write through handle 2, read back through handle 1
        db2.set_rating(imgs[0].id, Some("keeper")).unwrap();
        let rec = db.get_image_by_path(pid, "/test/dual/a.jpg").unwrap().unwrap();
        assert_eq!(rec.rating.as_deref(), Some("keeper"));
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn test_create_project() {
        let (db, db_path) = setup_db();
        let pid = db.get_or_create_project("/test/photos").unwrap();
        assert!(pid > 0);
        let projects = db.get_recent_projects().unwrap();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].id, pid);
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn test_sync_images() {
        let (db, db_path) = setup_db();
        let pid = db.get_or_create_project("/test/photos").unwrap();
        let paths = vec!["/test/photos/a.jpg".to_string(), "/test/photos/b.jpg".to_string()];
        db.sync_images(pid, &paths).unwrap();
        let images = db.get_images(pid).unwrap();
        assert_eq!(images.len(), 2);
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn test_sync_removes_deleted() {
        let (db, db_path) = setup_db();
        let pid = db.get_or_create_project("/test/photos").unwrap();
        db.sync_images(pid, &["/test/photos/a.jpg".to_string(), "/test/photos/b.jpg".to_string()]).unwrap();
        db.sync_images(pid, &["/test/photos/a.jpg".to_string()]).unwrap();
        assert_eq!(db.get_images(pid).unwrap().len(), 1);
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn test_set_rating() {
        let (db, db_path) = setup_db();
        let pid = db.get_or_create_project("/test").unwrap();
        let img = seed_image(&db, pid, "/test/img.jpg");
        db.set_rating(img.id, Some("GOOD")).unwrap();
        let updated = db.get_image_by_path(pid, "/test/img.jpg").unwrap().unwrap();
        assert_eq!(updated.rating.as_deref(), Some("GOOD"));
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn test_unrate() {
        let (db, db_path) = setup_db();
        let pid = db.get_or_create_project("/test").unwrap();
        let img = seed_image(&db, pid, "/test/img.jpg");
        db.set_rating(img.id, Some("GOOD")).unwrap();
        db.set_rating(img.id, None).unwrap();
        let updated = db.get_image_by_path(pid, "/test/img.jpg").unwrap().unwrap();
        assert_eq!(updated.rating, None);
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn test_pick_flag() {
        let (db, db_path) = setup_db();
        let pid = db.get_or_create_project("/test").unwrap();
        let img = seed_image(&db, pid, "/test/img.jpg");
        db.set_pick(img.id, true).unwrap();
        assert_eq!(db.get_image_by_path(pid, "/test/img.jpg").unwrap().unwrap().pick, 1);
        db.set_pick(img.id, false).unwrap();
        assert_eq!(db.get_image_by_path(pid, "/test/img.jpg").unwrap().unwrap().pick, 0);
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn test_star_rating() {
        let (db, db_path) = setup_db();
        let pid = db.get_or_create_project("/test").unwrap();
        let img = seed_image(&db, pid, "/test/img.jpg");
        db.set_star_rating(img.id, 3).unwrap();
        let updated = db.get_image_by_path(pid, "/test/img.jpg").unwrap().unwrap();
        assert_eq!(updated.star_rating, 3);
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn test_clear_ratings() {
        let (db, db_path) = setup_db();
        let pid = db.get_or_create_project("/test").unwrap();
        let img = seed_image(&db, pid, "/test/img.jpg");
        db.set_rating(img.id, Some("GOOD")).unwrap();
        db.clear_ratings(pid).unwrap();
        let updated = db.get_image_by_path(pid, "/test/img.jpg").unwrap().unwrap();
        assert_eq!(updated.rating, None);
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn test_picked_images() {
        let (db, db_path) = setup_db();
        let pid = db.get_or_create_project("/test").unwrap();
        let img = seed_image(&db, pid, "/test/img.jpg");
        db.set_pick(img.id, true).unwrap();
        let picked = db.get_picked_images(pid).unwrap();
        assert_eq!(picked.len(), 1);
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn test_rotation_and_blur_persist() {
        let (db, db_path) = setup_db();
        let pid = db.get_or_create_project("/test").unwrap();
        let img = seed_image(&db, pid, "/test/img.jpg");
        db.set_rotation(img.id, 270).unwrap();
        db.set_blur_score(img.id, 42.5).unwrap();
        let rec = db.get_image_by_path(pid, "/test/img.jpg").unwrap().unwrap();
        assert_eq!(rec.rotation, 270);
        assert_eq!(rec.blur_score, 42.5);
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn test_exif_date_queries_and_hierarchy() {
        let (db, db_path) = setup_db();
        let pid = db.get_or_create_project("/test").unwrap();
        // sync_images replaces the whole set, so seed all paths in ONE call
        db.sync_images(pid, &[
            "/test/a.jpg".to_string(),
            "/test/b.jpg".to_string(),
            "/test/no-date.jpg".to_string(),
        ]).unwrap();
        let a = db.get_image_by_path(pid, "/test/a.jpg").unwrap().unwrap();
        let b = db.get_image_by_path(pid, "/test/b.jpg").unwrap().unwrap();
        db.set_exif_data(a.id, Some(400), Some("f/2.8"), Some("1/250"), Some("50mm"),
            Some("50mm prime"), Some("Body X"), Some("2025-06-15 10:00"), None).unwrap();
        db.set_exif_data(b.id, None, None, None, None, None, None,
            Some("2025-06-16 09:00"), Some(90)).unwrap(); // rotation branch

        let rec = db.get_image_by_path(pid, "/test/a.jpg").unwrap().unwrap();
        assert_eq!(rec.iso, Some(400));
        assert_eq!(rec.aperture.as_deref(), Some("f/2.8"));
        assert_eq!(rec.camera_model.as_deref(), Some("Body X"));

        let day = db.get_images_by_date(pid, "2025-06-15").unwrap();
        assert_eq!(day.len(), 1);
        assert_eq!(day[0].path, "/test/a.jpg");
        let month = db.get_images_by_date(pid, "2025-06").unwrap();
        assert_eq!(month.len(), 2);

        let hier = db.get_date_hierarchy(pid).unwrap();
        assert_eq!(hier.len(), 2);
        assert_eq!((hier[0].year.as_str(), hier[0].month.as_str(), hier[0].day.as_str()),
            ("2025", "06", "16")); // DESC order
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn test_thumbnail_roundtrip_and_replace() {
        let (db, db_path) = setup_db();
        let pid = db.get_or_create_project("/test").unwrap();
        let img = seed_image(&db, pid, "/test/img.jpg");
        assert_eq!(db.get_thumbnail(img.id).unwrap(), None);
        db.save_thumbnail(img.id, &[1, 2, 3]).unwrap();
        assert_eq!(db.get_thumbnail(img.id).unwrap(), Some(vec![1, 2, 3]));
        db.save_thumbnail(img.id, &[9]).unwrap(); // INSERT OR REPLACE, not duplicate
        assert_eq!(db.get_thumbnail(img.id).unwrap(), Some(vec![9]));
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn test_category_crud_resets_matching_ratings() {
        let (db, db_path) = setup_db();
        let pid = db.get_or_create_project("/test").unwrap();
        let img = seed_image(&db, pid, "/test/img.jpg");
        db.set_rating(img.id, Some("keeper")).unwrap();

        db.save_category(CategoryRecord {
            id: 0, key_name: "keeper".into(), label: "Keeper".into(),
            folder_name: "KEEP".into(), shortcut_key: Some("K".into()),
            flash_color: "#fff".into(), sort_order: 9,
        }).unwrap();
        let cats = db.get_categories().unwrap();
        assert!(cats.iter().any(|c| c.key_name == "keeper" && c.folder_name == "KEEP"));

        db.delete_category("keeper").unwrap();
        let rec = db.get_image_by_path(pid, "/test/img.jpg").unwrap().unwrap();
        assert_eq!(rec.rating, None); // ratings of deleted category wiped
        assert!(!db.get_categories().unwrap().iter().any(|c| c.key_name == "keeper"));
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn test_keybinding_save_and_reset() {
        let (db, db_path) = setup_db();
        db.save_keybinding(KeybindingRecord { action_name: "undo".into(), shortcut_key: "U".into() }).unwrap();
        let binds = db.get_keybindings().unwrap();
        assert_eq!(binds.iter().find(|b| b.action_name == "undo").unwrap().shortcut_key, "U");
        db.reset_keybindings().unwrap();
        let binds = db.get_keybindings().unwrap();
        assert_eq!(binds.iter().find(|b| b.action_name == "undo").unwrap().shortcut_key, "Ctrl+Z");
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn test_hud_items_roundtrip() {
        let (db, db_path) = setup_db();
        db.save_hud_items(vec![
            HudItemRecord { action_name: "undo".into(), visible: 1, sort_order: 0, group_name: None },
            HudItemRecord { action_name: "pick".into(), visible: 0, sort_order: 1, group_name: Some("main".into()) },
        ]).unwrap();
        let items = db.get_hud_items().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[1].group_name.as_deref(), Some("main"));
        let _ = std::fs::remove_file(&db_path);
    }
}

