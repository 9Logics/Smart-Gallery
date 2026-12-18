use rusqlite::{Connection, Result};

pub fn init_db(conn: &Connection) -> Result<()> {
    conn.execute_batch("
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        PRAGMA foreign_keys = ON;

        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value TEXT
        );

        CREATE TABLE IF NOT EXISTS photos (
            path TEXT PRIMARY KEY,
            filename TEXT,
            date_taken TEXT,
            width INTEGER,
            height INTEGER,
            size INTEGER,
            file_type TEXT,
            latitude REAL,
            longitude REAL,
            place_name TEXT,
            hash TEXT,
            trashed_at TEXT,
            archived_at TEXT,
            is_favorite INTEGER DEFAULT 0,
            camera_make TEXT,
            camera_model TEXT,
            f_stop REAL,
            exposure_time TEXT,
            focal_length REAL,
            iso INTEGER,
            duration REAL,
            fps REAL,
            video_codec TEXT,
            ai_tags TEXT
        );

        CREATE TABLE IF NOT EXISTS faces (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            photo_path TEXT,
            x INTEGER,
            y INTEGER,
            w INTEGER,
            h INTEGER,
            person_id INTEGER,
            is_manual INTEGER DEFAULT 0,
            FOREIGN KEY(photo_path) REFERENCES photos(path) ON DELETE CASCADE,
            FOREIGN KEY(person_id) REFERENCES people(id) ON DELETE SET NULL
        );

        CREATE TABLE IF NOT EXISTS people (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT,
            cover_face_id INTEGER
        );

        CREATE TABLE IF NOT EXISTS albums (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT UNIQUE,
            cover_photo_path TEXT,
            created_at TEXT
        );

        CREATE TABLE IF NOT EXISTS album_photos (
            album_id INTEGER,
            photo_path TEXT,
            PRIMARY KEY(album_id, photo_path),
            FOREIGN KEY(album_id) REFERENCES albums(id) ON DELETE CASCADE,
            FOREIGN KEY(photo_path) REFERENCES photos(path) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS geocoding_cache (
            lat_rounded REAL,
            lon_rounded REAL,
            place_name TEXT,
            PRIMARY KEY(lat_rounded, lon_rounded)
        );

        CREATE TABLE IF NOT EXISTS photo_embeddings (
            photo_path TEXT PRIMARY KEY,
            clip_embedding BLOB,
            FOREIGN KEY(photo_path) REFERENCES photos(path) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS face_embeddings (
            face_id INTEGER PRIMARY KEY,
            embedding BLOB,
            FOREIGN KEY(face_id) REFERENCES faces(id) ON DELETE CASCADE
        );

        CREATE VIRTUAL TABLE IF NOT EXISTS photos_fts USING fts5(
            path UNINDEXED,
            ai_tags,
            place_name
        );

        CREATE TRIGGER IF NOT EXISTS photos_fts_insert AFTER INSERT ON photos BEGIN
            INSERT INTO photos_fts(path, ai_tags, place_name) VALUES (NEW.path, NEW.ai_tags, NEW.place_name);
        END;

        CREATE TRIGGER IF NOT EXISTS photos_fts_update AFTER UPDATE OF ai_tags, place_name ON photos BEGIN
            DELETE FROM photos_fts WHERE path = OLD.path;
            INSERT INTO photos_fts(path, ai_tags, place_name) VALUES (NEW.path, NEW.ai_tags, NEW.place_name);
        END;

        CREATE TRIGGER IF NOT EXISTS photos_fts_delete AFTER DELETE ON photos BEGIN
            DELETE FROM photos_fts WHERE path = OLD.path;
        END;

        CREATE INDEX IF NOT EXISTS idx_photos_date_taken ON photos(date_taken);
        CREATE INDEX IF NOT EXISTS idx_photos_trashed_at ON photos(trashed_at);
        CREATE INDEX IF NOT EXISTS idx_photos_archived_at ON photos(archived_at);
        CREATE INDEX IF NOT EXISTS idx_photos_is_favorite ON photos(is_favorite);
        CREATE INDEX IF NOT EXISTS idx_faces_photo_path ON faces(photo_path);
        CREATE INDEX IF NOT EXISTS idx_faces_person_id ON faces(person_id);
    ")?;

    // Column migrations for legacy DBs (ignore if already present)
    let migrations = [
        "ALTER TABLE photos ADD COLUMN iso INTEGER",
        "ALTER TABLE photos ADD COLUMN duration REAL",
        "ALTER TABLE photos ADD COLUMN fps REAL",
        "ALTER TABLE photos ADD COLUMN video_codec TEXT",
        "ALTER TABLE photos ADD COLUMN archived_at TEXT",
        "ALTER TABLE photos ADD COLUMN ai_tags TEXT",
        "ALTER TABLE photos ADD COLUMN is_favorite INTEGER DEFAULT 0",
        "ALTER TABLE photos ADD COLUMN trashed_at TEXT",
        "ALTER TABLE faces ADD COLUMN is_manual INTEGER DEFAULT 0",
    ];
    for sql in migrations {
        let _ = conn.execute(sql, []);
    }

    // Backfill FTS5 table if any rows are missing
    let _ = conn.execute(
        "INSERT OR REPLACE INTO photos_fts(path, ai_tags, place_name)
         SELECT path, ai_tags, place_name FROM photos
         WHERE path NOT IN (SELECT path FROM photos_fts)",
        [],
    );

    // Default theme
    let _ = conn.execute(
        "INSERT OR IGNORE INTO settings (key, value) VALUES ('theme', 'dark')",
        [],
    );

    Ok(())
}
