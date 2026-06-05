use crate::{
    local_metadata::LocalDiscovery,
    metadata::{self, MetadataCandidateDto, MetadataSearchContext},
    scanner::{MediaFile, MediaKindGuess},
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::{
    path::Path,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

pub struct AppState {
    connection: Mutex<Connection>,
    metadata_worker: Mutex<MetadataWorkerState>,
}

impl AppState {
    pub fn new(connection: Connection) -> Self {
        Self {
            connection: Mutex::new(connection),
            metadata_worker: Mutex::new(MetadataWorkerState::default()),
        }
    }

    pub fn with_connection<T>(
        &self,
        callback: impl FnOnce(&mut Connection) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| "Database connection is locked.".to_string())?;
        callback(&mut connection)
    }

    pub fn with_metadata_worker<T>(
        &self,
        callback: impl FnOnce(&mut MetadataWorkerState) -> T,
    ) -> Result<T, String> {
        let mut worker = self
            .metadata_worker
            .lock()
            .map_err(|_| "Metadata worker state is locked.".to_string())?;
        Ok(callback(&mut worker))
    }
}

#[derive(Debug, Clone, Default)]
pub struct MetadataWorkerState {
    pub running: bool,
    pub cancel_requested: bool,
    pub total_items: i64,
    pub completed_items: i64,
    pub deferred_items: i64,
    pub failed_items: i64,
    pub applied_items: i64,
    pub candidate_items: i64,
    pub changed_items: i64,
    pub last_error: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaSourceDto {
    pub id: i64,
    pub path: String,
    pub name: String,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaItemDto {
    pub id: i64,
    pub media_type: String,
    pub identity_key: Option<String>,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<i64>,
    pub overview: Option<String>,
    pub rating: Option<f64>,
    pub countries: Option<String>,
    pub genres: Option<String>,
    pub duration_ms: Option<i64>,
    pub file_count: i64,
    pub episode_count: i64,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub is_favorite: bool,
    pub user_rating: Option<f64>,
    pub last_played_at_ms: Option<i64>,
    pub watch_state: String,
}

#[derive(Debug, Clone)]
pub struct MetadataJobDto {
    pub id: i64,
    pub media_item_id: i64,
    pub attempt_count: i64,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileWatchStateDto {
    pub media_file_path: String,
    pub last_played_at_ms: Option<i64>,
    pub watch_state: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtworkAssetDto {
    pub id: i64,
    pub media_item_id: i64,
    pub kind: String,
    pub source: String,
    pub path: String,
    pub selected: bool,
    pub created_at_ms: i64,
    pub role: String,
    pub display_name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonalSectionsDto {
    pub continue_watching: Vec<MediaItemDto>,
    pub recently_played: Vec<MediaItemDto>,
    pub favorites: Vec<MediaItemDto>,
    pub high_rated: Vec<MediaItemDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderEntryDto {
    pub source_id: i64,
    pub source_name: String,
    pub folder_path: String,
    pub relative_folder: String,
    pub file_count: i64,
}

pub fn open_database(database_path: &Path) -> Result<Connection, Box<dyn std::error::Error>> {
    let connection = Connection::open(database_path)?;
    connection.pragma_update(None, "foreign_keys", "ON")?;
    run_migrations(&connection)?;
    Ok(connection)
}

pub fn run_migrations(connection: &Connection) -> rusqlite::Result<()> {
    let mut version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;

    if version < 1 {
        connection.execute_batch(
            r##"
            BEGIN;

            CREATE TABLE IF NOT EXISTS media_source (
                id INTEGER PRIMARY KEY,
                path TEXT NOT NULL UNIQUE,
                name TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS media_item (
                id INTEGER PRIMARY KEY,
                type TEXT NOT NULL CHECK (type IN ('movie', 'series', 'anime', 'unknown')),
                identity_key TEXT,
                title TEXT NOT NULL,
                original_title TEXT,
                year INTEGER,
                overview TEXT,
                rating REAL,
                countries TEXT,
                genres TEXT,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS media_file (
                id INTEGER PRIMARY KEY,
                source_id INTEGER NOT NULL,
                media_item_id INTEGER,
                path TEXT NOT NULL UNIQUE,
                relative_path TEXT,
                file_name TEXT NOT NULL,
                title TEXT NOT NULL,
                group_title TEXT,
                extension TEXT NOT NULL,
                size_bytes INTEGER NOT NULL,
                modified_ms INTEGER,
                quick_fingerprint TEXT,
                kind_guess TEXT NOT NULL CHECK (kind_guess IN ('movie', 'series', 'anime', 'unknown')),
                year INTEGER,
                season INTEGER,
                episode INTEGER,
                scan_status TEXT NOT NULL DEFAULT 'present',
                first_seen_ms INTEGER NOT NULL,
                last_seen_ms INTEGER NOT NULL,
                FOREIGN KEY (source_id) REFERENCES media_source(id) ON DELETE CASCADE,
                FOREIGN KEY (media_item_id) REFERENCES media_item(id) ON DELETE SET NULL
            );

            CREATE TABLE IF NOT EXISTS episode (
                id INTEGER PRIMARY KEY,
                media_item_id INTEGER NOT NULL,
                media_file_id INTEGER,
                season_number INTEGER,
                episode_number INTEGER,
                title TEXT,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL,
                FOREIGN KEY (media_item_id) REFERENCES media_item(id) ON DELETE CASCADE,
                FOREIGN KEY (media_file_id) REFERENCES media_file(id) ON DELETE SET NULL
            );

            CREATE TABLE IF NOT EXISTS artwork (
                id INTEGER PRIMARY KEY,
                media_item_id INTEGER,
                media_file_id INTEGER,
                kind TEXT NOT NULL CHECK (kind IN ('poster', 'fanart', 'backdrop', 'logo', 'thumbnail')),
                source TEXT NOT NULL CHECK (source IN ('local', 'tmdb', 'bangumi', 'manual', 'generated')),
                path TEXT NOT NULL,
                width INTEGER,
                height INTEGER,
                selected INTEGER NOT NULL DEFAULT 0,
                created_at_ms INTEGER NOT NULL,
                FOREIGN KEY (media_item_id) REFERENCES media_item(id) ON DELETE CASCADE,
                FOREIGN KEY (media_file_id) REFERENCES media_file(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS metadata_match (
                id INTEGER PRIMARY KEY,
                media_item_id INTEGER,
                media_file_id INTEGER,
                provider TEXT NOT NULL,
                external_id TEXT NOT NULL,
                title TEXT NOT NULL,
                year INTEGER,
                confidence REAL NOT NULL,
                status TEXT NOT NULL CHECK (status IN ('candidate', 'accepted', 'rejected', 'ignored')),
                payload_json TEXT,
                created_at_ms INTEGER NOT NULL,
                FOREIGN KEY (media_item_id) REFERENCES media_item(id) ON DELETE CASCADE,
                FOREIGN KEY (media_file_id) REFERENCES media_file(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS user_override (
                id INTEGER PRIMARY KEY,
                media_item_id INTEGER,
                media_file_id INTEGER,
                field TEXT NOT NULL,
                value TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL,
                FOREIGN KEY (media_item_id) REFERENCES media_item(id) ON DELETE CASCADE,
                FOREIGN KEY (media_file_id) REFERENCES media_file(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS playback_history (
                id INTEGER PRIMARY KEY,
                media_item_id INTEGER,
                media_file_id INTEGER NOT NULL,
                player_path TEXT NOT NULL,
                progress_ms INTEGER,
                played_at_ms INTEGER NOT NULL,
                FOREIGN KEY (media_item_id) REFERENCES media_item(id) ON DELETE SET NULL,
                FOREIGN KEY (media_file_id) REFERENCES media_file(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS favorite (
                id INTEGER PRIMARY KEY,
                media_item_id INTEGER NOT NULL UNIQUE,
                created_at_ms INTEGER NOT NULL,
                FOREIGN KEY (media_item_id) REFERENCES media_item(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS user_rating (
                id INTEGER PRIMARY KEY,
                media_item_id INTEGER NOT NULL UNIQUE,
                rating REAL NOT NULL,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL,
                FOREIGN KEY (media_item_id) REFERENCES media_item(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS scan_job (
                id INTEGER PRIMARY KEY,
                source_id INTEGER,
                status TEXT NOT NULL CHECK (status IN ('running', 'completed', 'failed', 'cancelled')),
                started_at_ms INTEGER NOT NULL,
                finished_at_ms INTEGER,
                files_found INTEGER NOT NULL DEFAULT 0,
                error_message TEXT,
                FOREIGN KEY (source_id) REFERENCES media_source(id) ON DELETE SET NULL
            );

            CREATE INDEX IF NOT EXISTS idx_media_source_path ON media_source(path);
            CREATE INDEX IF NOT EXISTS idx_media_file_path ON media_file(path);
            CREATE INDEX IF NOT EXISTS idx_media_file_source_id ON media_file(source_id);
            CREATE INDEX IF NOT EXISTS idx_media_file_kind_guess ON media_file(kind_guess);
            CREATE INDEX IF NOT EXISTS idx_media_file_last_seen ON media_file(last_seen_ms);
            CREATE INDEX IF NOT EXISTS idx_media_item_type ON media_item(type);
            CREATE UNIQUE INDEX IF NOT EXISTS idx_media_item_identity ON media_item(type, identity_key);
            CREATE INDEX IF NOT EXISTS idx_media_item_created_at ON media_item(created_at_ms);
            CREATE UNIQUE INDEX IF NOT EXISTS idx_episode_item_season_episode ON episode(media_item_id, season_number, episode_number);
            CREATE INDEX IF NOT EXISTS idx_playback_history_played_at ON playback_history(played_at_ms);
            CREATE INDEX IF NOT EXISTS idx_favorite_media_item_id ON favorite(media_item_id);
            CREATE INDEX IF NOT EXISTS idx_user_rating_media_item_id ON user_rating(media_item_id);
            CREATE TABLE IF NOT EXISTS watch_state (
                id INTEGER PRIMARY KEY,
                media_item_id INTEGER NOT NULL,
                media_file_id INTEGER,
                state TEXT NOT NULL CHECK (state IN ('unwatched', 'watching', 'watched')),
                updated_at_ms INTEGER NOT NULL,
                FOREIGN KEY (media_item_id) REFERENCES media_item(id) ON DELETE CASCADE,
                FOREIGN KEY (media_file_id) REFERENCES media_file(id) ON DELETE CASCADE
            );
            CREATE UNIQUE INDEX IF NOT EXISTS idx_watch_state_item_scope
                ON watch_state(media_item_id, COALESCE(media_file_id, 0));
            CREATE INDEX IF NOT EXISTS idx_watch_state_state ON watch_state(state);
            CREATE INDEX IF NOT EXISTS idx_scan_job_source_status ON scan_job(source_id, status);

            PRAGMA user_version = 3;

            COMMIT;
            "##,
        )?;
        version = 3;
    }

    if version < 2 {
        connection.execute_batch(
            r##"
            BEGIN;

            ALTER TABLE media_item ADD COLUMN identity_key TEXT;
            ALTER TABLE media_file ADD COLUMN relative_path TEXT;
            ALTER TABLE media_file ADD COLUMN group_title TEXT;
            ALTER TABLE media_file ADD COLUMN quick_fingerprint TEXT;
            ALTER TABLE media_file ADD COLUMN year INTEGER;

            UPDATE media_item
            SET identity_key = lower(type || ':' || title)
            WHERE identity_key IS NULL;

            UPDATE media_file
            SET
                relative_path = path,
                group_title = title,
                quick_fingerprint = lower(path || ':' || size_bytes || ':' || coalesce(modified_ms, '')),
                year = NULL
            WHERE relative_path IS NULL;

            CREATE UNIQUE INDEX IF NOT EXISTS idx_media_item_identity ON media_item(type, identity_key);
            CREATE INDEX IF NOT EXISTS idx_media_file_fingerprint ON media_file(quick_fingerprint);
            CREATE INDEX IF NOT EXISTS idx_media_file_scan_status ON media_file(scan_status);
            CREATE UNIQUE INDEX IF NOT EXISTS idx_episode_item_season_episode ON episode(media_item_id, season_number, episode_number);

            PRAGMA user_version = 2;

            COMMIT;
            "##,
        )?;
    }

    if version < 3 {
        connection.execute_batch(
            r##"
            BEGIN;

            DROP INDEX IF EXISTS idx_episode_item_season_episode;
            CREATE UNIQUE INDEX IF NOT EXISTS idx_episode_item_season_episode
                ON episode(media_item_id, season_number, episode_number);

            PRAGMA user_version = 3;

            COMMIT;
            "##,
        )?;
    }

    if version < 4 {
        connection.execute_batch(
            r##"
            BEGIN;

            CREATE UNIQUE INDEX IF NOT EXISTS idx_artwork_unique_local
                ON artwork(media_item_id, media_file_id, kind, source, path);
            CREATE INDEX IF NOT EXISTS idx_artwork_item_kind_selected
                ON artwork(media_item_id, kind, selected);

            PRAGMA user_version = 4;

            COMMIT;
            "##,
        )?;
    }

    if version < 5 {
        connection.execute_batch(
            r##"
            BEGIN;

            CREATE TABLE IF NOT EXISTS watch_state (
                id INTEGER PRIMARY KEY,
                media_item_id INTEGER NOT NULL,
                media_file_id INTEGER,
                state TEXT NOT NULL CHECK (state IN ('unwatched', 'watching', 'watched')),
                updated_at_ms INTEGER NOT NULL,
                FOREIGN KEY (media_item_id) REFERENCES media_item(id) ON DELETE CASCADE,
                FOREIGN KEY (media_file_id) REFERENCES media_file(id) ON DELETE CASCADE
            );
            CREATE UNIQUE INDEX IF NOT EXISTS idx_watch_state_item_scope
                ON watch_state(media_item_id, COALESCE(media_file_id, 0));
            CREATE INDEX IF NOT EXISTS idx_watch_state_state ON watch_state(state);

            PRAGMA user_version = 5;

            COMMIT;
            "##,
        )?;
    }

    if version < 6 {
        connection.execute_batch(
            r##"
            BEGIN;

            ALTER TABLE media_file ADD COLUMN episode_sort_key INTEGER;
            ALTER TABLE media_file ADD COLUMN episode_label TEXT;
            ALTER TABLE episode ADD COLUMN episode_sort_key INTEGER;
            ALTER TABLE episode ADD COLUMN episode_label TEXT;

            UPDATE media_file
            SET episode_sort_key = CASE WHEN episode IS NOT NULL AND episode > 0 THEN episode * 1000 ELSE NULL END
            WHERE episode_sort_key IS NULL;

            UPDATE episode
            SET episode_sort_key = CASE WHEN episode_number IS NOT NULL AND episode_number > 0 THEN episode_number * 1000 ELSE NULL END
            WHERE episode_sort_key IS NULL;

            DROP INDEX IF EXISTS idx_episode_item_season_episode;
            CREATE UNIQUE INDEX IF NOT EXISTS idx_episode_item_season_episode
                ON episode(media_item_id, season_number, episode_sort_key);

            PRAGMA user_version = 6;

            COMMIT;
            "##,
        )?;
    }

    if version < 7 {
        connection.execute_batch(
            r##"
            BEGIN;

            ALTER TABLE media_file ADD COLUMN duration_ms INTEGER;
            CREATE INDEX IF NOT EXISTS idx_media_file_duration_ms ON media_file(duration_ms);

            PRAGMA user_version = 7;

            COMMIT;
            "##,
        )?;
    }

    if version < 8 {
        connection.execute_batch(
            r##"
            BEGIN;

            ALTER TABLE media_item ADD COLUMN duration_ms INTEGER;

            PRAGMA user_version = 8;

            COMMIT;
            "##,
        )?;
    }

    if version < 9 {
        connection.execute_batch(
            r##"
            BEGIN;

            CREATE TABLE IF NOT EXISTS metadata_scan_state (
                media_item_id INTEGER PRIMARY KEY,
                last_scanned_at_ms INTEGER NOT NULL,
                status TEXT NOT NULL CHECK (status IN ('applied', 'candidates', 'empty', 'failed', 'skipped')),
                candidate_count INTEGER NOT NULL DEFAULT 0,
                failure_count INTEGER NOT NULL DEFAULT 0,
                last_error TEXT,
                FOREIGN KEY (media_item_id) REFERENCES media_item(id) ON DELETE CASCADE
            );

            CREATE INDEX IF NOT EXISTS idx_metadata_scan_state_last_scanned
                ON metadata_scan_state(last_scanned_at_ms);

            PRAGMA user_version = 9;

            COMMIT;
            "##,
        )?;
    }

    if version < 10 {
        connection.execute_batch(
            r##"
            BEGIN;

            CREATE TABLE IF NOT EXISTS metadata_job (
                id INTEGER PRIMARY KEY,
                media_item_id INTEGER NOT NULL,
                job_kind TEXT NOT NULL DEFAULT 'search' CHECK (job_kind IN ('search', 'artwork_thumb', 'artwork_full')),
                priority INTEGER NOT NULL DEFAULT 0,
                status TEXT NOT NULL DEFAULT 'queued' CHECK (status IN ('queued', 'running', 'completed', 'failed', 'cancelled')),
                attempt_count INTEGER NOT NULL DEFAULT 0,
                next_run_at_ms INTEGER NOT NULL DEFAULT 0,
                last_error TEXT,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL,
                FOREIGN KEY (media_item_id) REFERENCES media_item(id) ON DELETE CASCADE,
                UNIQUE(media_item_id, job_kind)
            );

            CREATE INDEX IF NOT EXISTS idx_metadata_job_status_priority
                ON metadata_job(status, next_run_at_ms, priority DESC, created_at_ms ASC);

            PRAGMA user_version = 10;

            COMMIT;
            "##,
        )?;
    }

    if version < 11 {
        connection.execute_batch(
            r##"
            BEGIN;

            ALTER TABLE metadata_scan_state RENAME TO metadata_scan_state_old;
            CREATE TABLE metadata_scan_state (
                media_item_id INTEGER PRIMARY KEY,
                last_scanned_at_ms INTEGER NOT NULL,
                status TEXT NOT NULL CHECK (status IN ('applied', 'candidates', 'empty', 'failed', 'skipped', 'deferred')),
                candidate_count INTEGER NOT NULL DEFAULT 0,
                failure_count INTEGER NOT NULL DEFAULT 0,
                last_error TEXT,
                FOREIGN KEY (media_item_id) REFERENCES media_item(id) ON DELETE CASCADE
            );
            INSERT INTO metadata_scan_state (
                media_item_id, last_scanned_at_ms, status, candidate_count, failure_count, last_error
            )
            SELECT media_item_id, last_scanned_at_ms, status, candidate_count, failure_count, last_error
            FROM metadata_scan_state_old;
            DROP TABLE metadata_scan_state_old;

            CREATE INDEX IF NOT EXISTS idx_metadata_scan_state_last_scanned
                ON metadata_scan_state(last_scanned_at_ms);

            PRAGMA user_version = 11;

            COMMIT;
            "##,
        )?;
    }

    Ok(())
}

pub fn save_scan_results(
    connection: &mut Connection,
    root: &Path,
    files: &[MediaFile],
) -> Result<(), String> {
    let now = now_ms();
    let tx = connection.transaction().map_err(db_error)?;
    let source_id = upsert_media_source(&tx, root, now)?;
    let scan_job_id = insert_scan_job(&tx, source_id, now)?;

    tx.execute(
        "UPDATE media_file SET scan_status = 'missing' WHERE source_id = ?1",
        params![source_id],
    )
    .map_err(db_error)?;

    for file in files {
        let media_item_id = upsert_minimal_media_item(&tx, file, now)?;
        let media_file_id = upsert_media_file(&tx, source_id, media_item_id, file, now)?;
        upsert_episode_if_needed(&tx, media_item_id, media_file_id, file, now)?;
        let discovery = crate::local_metadata::discover_for_file(file);
        apply_local_discovery(&tx, media_item_id, media_file_id, &discovery, now)?;
    }

    cleanup_orphan_media_items(&tx)?;

    tx.execute(
        "UPDATE scan_job SET status = 'completed', finished_at_ms = ?1, files_found = ?2 WHERE id = ?3",
        params![now, files.len() as i64, scan_job_id],
    )
    .map_err(db_error)?;

    tx.commit().map_err(db_error)
}

pub fn repair_movie_context_misclassified_files(
    connection: &mut Connection,
) -> Result<usize, String> {
    let candidates = {
        let mut statement = connection
            .prepare(
                r##"
                SELECT
                    media_source.path,
                    media_file.id,
                    media_file.path,
                    media_file.size_bytes,
                    media_file.duration_ms,
                    media_file.modified_ms,
                    media_file.quick_fingerprint
                FROM media_file
                INNER JOIN media_source ON media_source.id = media_file.source_id
                WHERE media_file.scan_status = 'present'
                    AND (
                        media_file.kind_guess <> 'movie'
                        OR media_file.season IS NOT NULL
                        OR media_file.episode IS NOT NULL
                    )
                ORDER BY media_file.id ASC
                LIMIT 2000
                "##,
            )
            .map_err(db_error)?;

        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, Option<i64>>(4)?,
                    row.get::<_, Option<i64>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                ))
            })
            .map_err(db_error)?;

        collect_rows(rows)?
    };

    if candidates.is_empty() {
        return Ok(0);
    }

    let now = now_ms();
    let tx = connection.transaction().map_err(db_error)?;
    let mut repaired = 0_usize;

    for (root, media_file_id, path, size_bytes, duration_ms, modified_ms, quick_fingerprint) in
        candidates
    {
        let root_path = Path::new(&root);
        let file_path = Path::new(&path);
        let rescanned = crate::scanner::media_file_from_existing_path(
            root_path,
            file_path.to_path_buf(),
            size_bytes.max(0) as u64,
            duration_ms.map(|value| value.max(0) as u64),
            modified_ms.map(|value| value.max(0) as u128),
            quick_fingerprint,
        );

        if !matches!(rescanned.kind_guess, crate::scanner::MediaKindGuess::Movie)
            || rescanned.season.is_some()
            || rescanned.episode.is_some()
        {
            continue;
        }

        let source_id = upsert_media_source(&tx, root_path, now)?;
        let media_item_id = upsert_minimal_media_item(&tx, &rescanned, now)?;
        tx.execute(
            "DELETE FROM episode WHERE media_file_id = ?1",
            params![media_file_id],
        )
        .map_err(db_error)?;
        upsert_media_file(&tx, source_id, media_item_id, &rescanned, now)?;
        repaired += 1;
    }

    cleanup_orphan_media_items(&tx)?;
    tx.commit().map_err(db_error)?;
    Ok(repaired)
}

pub fn list_media_sources(connection: &Connection) -> Result<Vec<MediaSourceDto>, String> {
    let mut statement = connection
        .prepare(
            r##"
            SELECT id, path, name, created_at_ms, updated_at_ms
            FROM media_source
            ORDER BY updated_at_ms DESC, id DESC
            "##,
        )
        .map_err(db_error)?;

    let rows = statement
        .query_map([], |row| {
            Ok(MediaSourceDto {
                id: row.get(0)?,
                path: row.get(1)?,
                name: row.get(2)?,
                created_at_ms: row.get(3)?,
                updated_at_ms: row.get(4)?,
            })
        })
        .map_err(db_error)?;

    collect_rows(rows)
}

pub fn list_media_files(connection: &Connection) -> Result<Vec<MediaFile>, String> {
    let mut statement = connection
        .prepare(
            r##"
            SELECT
                media_file.path,
                media_file.relative_path,
                media_file.file_name,
                media_file.title,
                media_file.group_title,
                media_file.extension,
                media_file.size_bytes,
                media_file.duration_ms,
                media_file.modified_ms,
                media_file.quick_fingerprint,
                media_file.kind_guess,
                media_file.year,
                media_file.season,
                media_file.episode,
                media_file.episode_sort_key,
                media_file.episode_label,
                (
                    SELECT artwork.path
                    FROM artwork
                    WHERE artwork.media_item_id = media_file.media_item_id
                        AND artwork.kind = 'poster'
                        AND artwork.selected = 1
                    ORDER BY artwork.id DESC
                    LIMIT 1
                ) AS poster_path,
                (
                    SELECT artwork.path
                    FROM artwork
                    WHERE artwork.media_item_id = media_file.media_item_id
                        AND artwork.kind IN ('backdrop', 'fanart')
                        AND artwork.selected = 1
                    ORDER BY artwork.id DESC
                    LIMIT 1
                ) AS backdrop_path
            FROM media_file
            WHERE media_file.scan_status = 'present'
            ORDER BY media_file.last_seen_ms DESC, media_file.title ASC
            LIMIT 500
            "##,
        )
        .map_err(db_error)?;

    let rows = statement
        .query_map([], |row| {
            let kind_guess: String = row.get(10)?;
            Ok(MediaFile {
                path: row.get(0)?,
                relative_path: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                file_name: row.get(2)?,
                title: row.get(3)?,
                group_title: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                extension: row.get(5)?,
                size_bytes: row.get::<_, i64>(6)? as u64,
                duration_ms: row.get::<_, Option<i64>>(7)?.map(|value| value as u64),
                modified_ms: row.get::<_, Option<i64>>(8)?.map(|value| value as u128),
                quick_fingerprint: row.get::<_, Option<String>>(9)?.unwrap_or_default(),
                kind_guess: match kind_guess.as_str() {
                    "series" => crate::scanner::MediaKindGuess::Series,
                    "anime" => crate::scanner::MediaKindGuess::Anime,
                    _ => crate::scanner::MediaKindGuess::Movie,
                },
                year: row.get::<_, Option<i64>>(11)?.map(|value| value as u32),
                season: positive_u32(row.get::<_, Option<i64>>(12)?),
                episode: positive_u32(row.get::<_, Option<i64>>(13)?),
                episode_sort_key: positive_u32(row.get::<_, Option<i64>>(14)?),
                episode_label: row.get(15)?,
                poster_path: row.get(16)?,
                backdrop_path: row.get(17)?,
            })
        })
        .map_err(db_error)?;

    collect_rows(rows)
}

pub fn list_media_files_for_item(
    connection: &Connection,
    media_item_id: i64,
) -> Result<Vec<MediaFile>, String> {
    let mut statement = connection
        .prepare(
            r##"
            SELECT
                media_file.path,
                media_file.relative_path,
                media_file.file_name,
                media_file.title,
                media_file.group_title,
                media_file.extension,
                media_file.size_bytes,
                media_file.duration_ms,
                media_file.modified_ms,
                media_file.quick_fingerprint,
                media_file.kind_guess,
                media_file.year,
                media_file.season,
                media_file.episode,
                media_file.episode_sort_key,
                media_file.episode_label,
                (
                    SELECT artwork.path
                    FROM artwork
                    WHERE artwork.media_item_id = media_file.media_item_id
                        AND artwork.kind = 'poster'
                        AND artwork.selected = 1
                    ORDER BY artwork.id DESC
                    LIMIT 1
                ) AS poster_path,
                (
                    SELECT artwork.path
                    FROM artwork
                    WHERE artwork.media_item_id = media_file.media_item_id
                        AND artwork.kind IN ('backdrop', 'fanart')
                        AND artwork.selected = 1
                    ORDER BY artwork.id DESC
                    LIMIT 1
                ) AS backdrop_path
            FROM media_file
            WHERE media_file.scan_status = 'present'
                AND media_file.media_item_id = ?1
            ORDER BY
                COALESCE(media_file.season, 0) ASC,
                COALESCE(media_file.episode_sort_key, media_file.episode * 1000, 0) ASC,
                media_file.title ASC
            "##,
        )
        .map_err(db_error)?;

    let rows = statement
        .query_map(params![media_item_id], |row| {
            let kind_guess: String = row.get(10)?;
            Ok(MediaFile {
                path: row.get(0)?,
                relative_path: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                file_name: row.get(2)?,
                title: row.get(3)?,
                group_title: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                extension: row.get(5)?,
                size_bytes: row.get::<_, i64>(6)? as u64,
                duration_ms: row.get::<_, Option<i64>>(7)?.map(|value| value as u64),
                modified_ms: row.get::<_, Option<i64>>(8)?.map(|value| value as u128),
                quick_fingerprint: row.get::<_, Option<String>>(9)?.unwrap_or_default(),
                kind_guess: match kind_guess.as_str() {
                    "series" => crate::scanner::MediaKindGuess::Series,
                    "anime" => crate::scanner::MediaKindGuess::Anime,
                    _ => crate::scanner::MediaKindGuess::Movie,
                },
                year: row.get::<_, Option<i64>>(11)?.map(|value| value as u32),
                season: positive_u32(row.get::<_, Option<i64>>(12)?),
                episode: positive_u32(row.get::<_, Option<i64>>(13)?),
                episode_sort_key: positive_u32(row.get::<_, Option<i64>>(14)?),
                episode_label: row.get(15)?,
                poster_path: row.get(16)?,
                backdrop_path: row.get(17)?,
            })
        })
        .map_err(db_error)?;

    collect_rows(rows)
}

pub fn list_media_items(connection: &Connection) -> Result<Vec<MediaItemDto>, String> {
    let mut statement = connection
        .prepare(
            r##"
            SELECT
                media_item.id,
                media_item.type,
                media_item.identity_key,
                media_item.title,
                media_item.original_title,
                media_item.year,
                media_item.overview,
                media_item.rating,
                media_item.countries,
                media_item.genres,
                media_item.duration_ms,
                COUNT(DISTINCT media_file.id) AS file_count,
                COUNT(DISTINCT episode.id) AS episode_count,
                media_item.created_at_ms,
                media_item.updated_at_ms,
                (
                    SELECT artwork.path
                    FROM artwork
                    WHERE artwork.media_item_id = media_item.id
                        AND artwork.kind = 'poster'
                        AND artwork.selected = 1
                    ORDER BY artwork.id DESC
                    LIMIT 1
                ) AS poster_path,
                (
                    SELECT artwork.path
                    FROM artwork
                    WHERE artwork.media_item_id = media_item.id
                        AND artwork.kind IN ('backdrop', 'fanart')
                        AND artwork.selected = 1
                    ORDER BY artwork.id DESC
                    LIMIT 1
                ) AS backdrop_path,
                EXISTS(
                    SELECT 1 FROM favorite WHERE favorite.media_item_id = media_item.id
                ) AS is_favorite,
                (
                    SELECT user_rating.rating
                    FROM user_rating
                    WHERE user_rating.media_item_id = media_item.id
                    LIMIT 1
                ) AS user_rating,
                (
                    SELECT MAX(playback_history.played_at_ms)
                    FROM playback_history
                    WHERE playback_history.media_item_id = media_item.id
                ) AS last_played_at_ms,
                (
                    SELECT watch_state.state
                    FROM watch_state
                    WHERE watch_state.media_item_id = media_item.id
                        AND watch_state.media_file_id IS NULL
                    ORDER BY watch_state.updated_at_ms DESC
                    LIMIT 1
                ) AS explicit_watch_state
            FROM media_item
            LEFT JOIN media_file ON media_file.media_item_id = media_item.id AND media_file.scan_status = 'present'
            LEFT JOIN episode ON episode.media_item_id = media_item.id
            GROUP BY media_item.id
            HAVING COUNT(DISTINCT media_file.id) > 0
            ORDER BY media_item.updated_at_ms DESC, media_item.title ASC
            LIMIT 500
            "##,
        )
        .map_err(db_error)?;

    let rows = statement
        .query_map([], |row| {
            Ok(MediaItemDto {
                id: row.get(0)?,
                media_type: row.get(1)?,
                identity_key: row.get(2)?,
                title: row.get(3)?,
                original_title: row.get(4)?,
                year: row.get(5)?,
                overview: row.get(6)?,
                rating: row.get(7)?,
                countries: row.get(8)?,
                genres: row.get(9)?,
                duration_ms: row.get(10)?,
                file_count: row.get(11)?,
                episode_count: row.get(12)?,
                created_at_ms: row.get(13)?,
                updated_at_ms: row.get(14)?,
                poster_path: row.get(15)?,
                backdrop_path: row.get(16)?,
                is_favorite: row.get::<_, i64>(17)? != 0,
                user_rating: row.get(18)?,
                last_played_at_ms: row.get(19)?,
                watch_state: computed_watch_state(row.get::<_, Option<String>>(20)?, row.get(19)?),
            })
        })
        .map_err(db_error)?;

    let mut values = collect_rows(rows)?;
    attach_candidate_artwork_previews(connection, &mut values)?;
    Ok(values)
}

#[allow(clippy::too_many_arguments)]
pub fn list_media_items_filtered(
    connection: &Connection,
    query: Option<String>,
    media_type: Option<String>,
    genre: Option<String>,
    country: Option<String>,
    year: Option<i64>,
    sort: Option<String>,
    only_favorites: Option<bool>,
    high_rated: Option<bool>,
    limit: Option<i64>,
) -> Result<Vec<MediaItemDto>, String> {
    let mut items = list_media_items(connection)?;
    let query = normalized_filter(query);
    let media_type = normalized_filter(media_type);
    let genre = normalized_filter(genre);
    let country = normalized_filter(country);
    let favorite_ids = if only_favorites.unwrap_or(false) {
        load_favorite_item_ids(connection)?
    } else {
        std::collections::HashSet::new()
    };
    let recent_played = load_recent_played(connection)?;
    let file_search_ids = if let Some(query) = &query {
        load_file_search_item_ids(connection, query)?
    } else {
        std::collections::HashSet::new()
    };

    items.retain(|item| {
        if let Some(media_type) = &media_type {
            if item.media_type != *media_type {
                return false;
            }
        }

        if let Some(genre) = &genre {
            if !lowercase_contains(item.genres.as_deref(), genre) {
                return false;
            }
        }

        if let Some(country) = &country {
            if !lowercase_contains(item.countries.as_deref(), country) {
                return false;
            }
        }

        if let Some(year) = year {
            if item.year != Some(year) {
                return false;
            }
        }

        if only_favorites.unwrap_or(false) && !favorite_ids.contains(&item.id) {
            return false;
        }

        if high_rated.unwrap_or(false) && item.rating.unwrap_or_default() < 8.0 {
            return false;
        }

        if let Some(query) = &query {
            let text_match = lowercase_contains(Some(&item.title), query)
                || lowercase_contains(item.original_title.as_deref(), query)
                || lowercase_contains(item.genres.as_deref(), query)
                || lowercase_contains(item.countries.as_deref(), query);
            if !text_match && !file_search_ids.contains(&item.id) {
                return false;
            }
        }

        true
    });

    match sort.as_deref().unwrap_or("recent") {
        "title" => items.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase())),
        "year" => items.sort_by(|a, b| {
            b.year
                .unwrap_or_default()
                .cmp(&a.year.unwrap_or_default())
                .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        }),
        "rating" => items.sort_by(|a, b| {
            b.rating
                .unwrap_or_default()
                .partial_cmp(&a.rating.unwrap_or_default())
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(b.updated_at_ms.cmp(&a.updated_at_ms))
        }),
        "recentPlayed" => items.sort_by(|a, b| {
            recent_played
                .get(&b.id)
                .copied()
                .unwrap_or_default()
                .cmp(&recent_played.get(&a.id).copied().unwrap_or_default())
                .then(b.updated_at_ms.cmp(&a.updated_at_ms))
        }),
        _ => items.sort_by(|a, b| {
            b.updated_at_ms
                .cmp(&a.updated_at_ms)
                .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        }),
    }

    let limit = limit.unwrap_or(500).clamp(1, 1000) as usize;
    items.truncate(limit);
    Ok(items)
}

pub fn list_media_folders(connection: &Connection) -> Result<Vec<FolderEntryDto>, String> {
    let mut statement = connection
        .prepare(
            r##"
            SELECT
                media_source.id,
                media_source.name,
                media_source.path,
                media_file.relative_path,
                media_file.path
            FROM media_file
            INNER JOIN media_source ON media_source.id = media_file.source_id
            WHERE media_file.scan_status = 'present'
            ORDER BY media_source.name ASC, media_file.relative_path ASC
            LIMIT 5000
            "##,
        )
        .map_err(db_error)?;

    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                row.get::<_, String>(4)?,
            ))
        })
        .map_err(db_error)?;

    let mut folders = std::collections::BTreeMap::<(i64, String, String, String), i64>::new();
    for row in rows {
        let (source_id, source_name, source_path, relative_path, absolute_path) =
            row.map_err(db_error)?;
        let relative_folder = parent_folder(&relative_path);
        let folder_path = if relative_folder.is_empty() {
            source_path
        } else {
            Path::new(&source_path)
                .join(&relative_folder)
                .to_string_lossy()
                .to_string()
        };

        let key = (source_id, source_name, folder_path, relative_folder);
        *folders.entry(key).or_insert(0) += 1;

        if relative_path.is_empty() {
            let absolute_folder = parent_folder(&absolute_path);
            if !absolute_folder.is_empty() {
                let key = (
                    source_id,
                    "Unknown source".to_string(),
                    absolute_folder.clone(),
                    absolute_folder,
                );
                *folders.entry(key).or_insert(0) += 1;
            }
        }
    }

    Ok(folders
        .into_iter()
        .map(
            |((source_id, source_name, folder_path, relative_folder), file_count)| FolderEntryDto {
                source_id,
                source_name,
                folder_path,
                relative_folder,
                file_count,
            },
        )
        .collect())
}

pub fn list_media_files_in_folder(
    connection: &Connection,
    folder_path: String,
) -> Result<Vec<MediaFile>, String> {
    let normalized_folder = normalize_path_for_compare(&folder_path);
    let mut statement = connection
        .prepare(
            r##"
            SELECT
                media_file.path,
                media_file.relative_path,
                media_file.file_name,
                media_file.title,
                media_file.group_title,
                media_file.extension,
                media_file.size_bytes,
                media_file.duration_ms,
                media_file.modified_ms,
                media_file.quick_fingerprint,
                media_file.kind_guess,
                media_file.year,
                media_file.season,
                media_file.episode,
                media_file.episode_sort_key,
                media_file.episode_label,
                (
                    SELECT artwork.path
                    FROM artwork
                    WHERE artwork.media_item_id = media_file.media_item_id
                        AND artwork.kind = 'poster'
                        AND artwork.selected = 1
                    ORDER BY artwork.id DESC
                    LIMIT 1
                ) AS poster_path,
                (
                    SELECT artwork.path
                    FROM artwork
                    WHERE artwork.media_item_id = media_file.media_item_id
                        AND artwork.kind IN ('backdrop', 'fanart')
                        AND artwork.selected = 1
                    ORDER BY artwork.id DESC
                    LIMIT 1
                ) AS backdrop_path
            FROM media_file
            WHERE media_file.scan_status = 'present'
            ORDER BY media_file.relative_path ASC, media_file.title ASC
            LIMIT 5000
            "##,
        )
        .map_err(db_error)?;

    let rows = statement
        .query_map([], |row| {
            let kind_guess: String = row.get(10)?;
            Ok(MediaFile {
                path: row.get(0)?,
                relative_path: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                file_name: row.get(2)?,
                title: row.get(3)?,
                group_title: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                extension: row.get(5)?,
                size_bytes: row.get::<_, i64>(6)? as u64,
                duration_ms: row.get::<_, Option<i64>>(7)?.map(|value| value as u64),
                modified_ms: row.get::<_, Option<i64>>(8)?.map(|value| value as u128),
                quick_fingerprint: row.get::<_, Option<String>>(9)?.unwrap_or_default(),
                kind_guess: match kind_guess.as_str() {
                    "series" => crate::scanner::MediaKindGuess::Series,
                    "anime" => crate::scanner::MediaKindGuess::Anime,
                    _ => crate::scanner::MediaKindGuess::Movie,
                },
                year: row.get::<_, Option<i64>>(11)?.map(|value| value as u32),
                season: positive_u32(row.get::<_, Option<i64>>(12)?),
                episode: positive_u32(row.get::<_, Option<i64>>(13)?),
                episode_sort_key: positive_u32(row.get::<_, Option<i64>>(14)?),
                episode_label: row.get(15)?,
                poster_path: row.get(16)?,
                backdrop_path: row.get(17)?,
            })
        })
        .map_err(db_error)?;

    let mut values = Vec::new();
    for row in rows {
        let file = row.map_err(db_error)?;
        if parent_folder_matches(&file.path, &normalized_folder) {
            values.push(file);
        }
    }
    Ok(values)
}

pub fn get_metadata_search_context(
    connection: &Connection,
    media_item_id: i64,
) -> Result<MetadataSearchContext, String> {
    let (media_type, title, original_title, year) = connection
        .query_row(
            r##"
            SELECT type, title, original_title, year
            FROM media_item
            WHERE id = ?1
            "##,
            params![media_item_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<i64>>(3)?,
                ))
            },
        )
        .optional()
        .map_err(db_error)?
        .ok_or_else(|| "Media item not found.".to_string())?;
    let season = connection
        .query_row(
            "SELECT MIN(season) FROM media_file WHERE media_item_id = ?1 AND scan_status = 'present' AND season IS NOT NULL",
            params![media_item_id],
            |row| row.get::<_, Option<i64>>(0),
        )
        .optional()
        .map_err(db_error)?
        .flatten();

    let mut statement = connection
        .prepare(
            r##"
            SELECT file_name, group_title, relative_path, path
            FROM media_file
            WHERE media_item_id = ?1 AND scan_status = 'present'
            ORDER BY relative_path ASC, file_name ASC
            LIMIT 40
            "##,
        )
        .map_err(db_error)?;
    let rows = statement
        .query_map(params![media_item_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                row.get::<_, String>(3)?,
            ))
        })
        .map_err(db_error)?;

    let mut file_names = Vec::new();
    let mut folder_names = Vec::new();
    for row in rows {
        let (file_name, group_title, relative_path, absolute_path) = row.map_err(db_error)?;
        let group_title = group_title.trim();
        if !group_title.is_empty() && !file_names.iter().any(|value| value == group_title) {
            file_names.push(group_title.to_string());
        }
        file_names.push(file_name);
        let folder = parent_folder(if relative_path.is_empty() {
            &absolute_path
        } else {
            &relative_path
        });
        if !folder.is_empty() && !folder_names.contains(&folder) {
            folder_names.push(folder);
        }
    }

    Ok(MetadataSearchContext {
        media_item_id,
        media_type,
        title,
        original_title,
        year,
        season,
        file_names,
        folder_names,
    })
}

pub fn replace_metadata_candidates(
    connection: &mut Connection,
    media_item_id: i64,
    candidates: &[MetadataCandidateDto],
) -> Result<(), String> {
    let now = now_ms();
    let tx = connection.transaction().map_err(db_error)?;
    tx.execute(
        "DELETE FROM metadata_match WHERE media_item_id = ?1 AND status = 'candidate'",
        params![media_item_id],
    )
    .map_err(db_error)?;

    for candidate in candidates {
        let payload_json = serde_json::to_string(candidate)
            .map_err(|error| format!("Serialize metadata candidate failed: {error}"))?;
        tx.execute(
            r##"
            INSERT INTO metadata_match (
                media_item_id, media_file_id, provider, external_id, title, year,
                confidence, status, payload_json, created_at_ms
            )
            VALUES (?1, NULL, ?2, ?3, ?4, ?5, ?6, 'candidate', ?7, ?8)
            "##,
            params![
                media_item_id,
                candidate.provider,
                candidate.external_id,
                candidate.title,
                candidate.year,
                candidate.confidence,
                payload_json,
                now,
            ],
        )
        .map_err(db_error)?;
    }

    tx.commit().map_err(db_error)
}

pub fn list_auto_metadata_contexts(
    connection: &Connection,
    limit: i64,
    retry_after_ms: i64,
) -> Result<Vec<MetadataSearchContext>, String> {
    let limit = limit.clamp(1, 500);
    let retry_cutoff = now_ms().saturating_sub(retry_after_ms.max(60_000));
    let item_ids = {
        let mut statement = connection
            .prepare(
                r##"
                SELECT media_item.id
                FROM media_item
                INNER JOIN media_file ON media_file.media_item_id = media_item.id
                    AND media_file.scan_status = 'present'
                WHERE NOT EXISTS (
                    SELECT 1 FROM user_override WHERE user_override.media_item_id = media_item.id
                )
                    AND (
                        media_item.type = 'unknown'
                        OR media_item.year IS NULL
                        OR media_item.overview IS NULL
                        OR media_item.duration_ms IS NULL
                        OR NOT EXISTS (
                            SELECT 1
                            FROM artwork
                            WHERE artwork.media_item_id = media_item.id
                                AND artwork.kind = 'poster'
                                AND artwork.selected = 1
                        )
                        OR NOT EXISTS (
                            SELECT 1
                            FROM artwork
                            WHERE artwork.media_item_id = media_item.id
                                AND artwork.kind IN ('backdrop', 'fanart')
                                AND artwork.selected = 1
                        )
                        OR EXISTS (
                            SELECT 1
                            FROM metadata_match
                            WHERE metadata_match.media_item_id = media_item.id
                                AND metadata_match.status = 'accepted'
                                AND metadata_match.confidence < 0.88
                        )
                    )
                    AND (
                        NOT EXISTS (
                            SELECT 1
                            FROM metadata_match
                            WHERE metadata_match.media_item_id = media_item.id
                                AND (
                                    metadata_match.status = 'accepted'
                                    AND metadata_match.confidence >= 0.88
                                )
                        )
                        OR EXISTS (
                            SELECT 1
                            FROM metadata_match
                            WHERE metadata_match.media_item_id = media_item.id
                                AND metadata_match.status = 'accepted'
                                AND metadata_match.confidence < 0.88
                        )
                        OR (
                            NOT EXISTS (
                                SELECT 1
                                FROM metadata_match
                                WHERE metadata_match.media_item_id = media_item.id
                                    AND metadata_match.status = 'accepted'
                            )
                            AND NOT EXISTS (
                                SELECT 1
                                FROM metadata_match
                                WHERE metadata_match.media_item_id = media_item.id
                                    AND metadata_match.status = 'candidate'
                            )
                        )
                    )
                    AND (
                        NOT EXISTS (
                            SELECT 1
                            FROM metadata_scan_state
                            WHERE metadata_scan_state.media_item_id = media_item.id
                        )
                        OR EXISTS (
                            SELECT 1
                            FROM metadata_scan_state
                            WHERE metadata_scan_state.media_item_id = media_item.id
                                AND metadata_scan_state.failure_count < 3
                                AND (
                                    (
                                        metadata_scan_state.last_scanned_at_ms < ?2
                                        AND metadata_scan_state.status <> 'candidates'
                                    )
                                    OR metadata_scan_state.status IN ('empty', 'skipped')
                                    OR (
                                        metadata_scan_state.status = 'applied'
                                        AND (
                                            NOT EXISTS (
                                                SELECT 1
                                                FROM artwork
                                                WHERE artwork.media_item_id = media_item.id
                                                    AND artwork.kind = 'poster'
                                                    AND artwork.selected = 1
                                            )
                                            OR NOT EXISTS (
                                                SELECT 1
                                                FROM artwork
                                                WHERE artwork.media_item_id = media_item.id
                                                    AND artwork.kind IN ('backdrop', 'fanart')
                                                    AND artwork.selected = 1
                                            )
                                        )
                                    )
                                    OR (
                                        metadata_scan_state.status = 'applied'
                                        AND EXISTS (
                                            SELECT 1
                                            FROM metadata_match
                                            WHERE metadata_match.media_item_id = media_item.id
                                                AND metadata_match.status = 'accepted'
                                                AND metadata_match.confidence < 0.88
                                        )
                                    )
                                )
                        )
                    )
                GROUP BY media_item.id
                ORDER BY COALESCE((
                    SELECT metadata_scan_state.last_scanned_at_ms
                    FROM metadata_scan_state
                    WHERE metadata_scan_state.media_item_id = media_item.id
                ), 0) ASC, media_item.id ASC
                LIMIT ?1
                "##,
            )
            .map_err(db_error)?;
        let rows = statement
            .query_map(params![limit, retry_cutoff], |row| row.get::<_, i64>(0))
            .map_err(db_error)?;
        collect_rows(rows)?
    };

    item_ids
        .into_iter()
        .map(|item_id| get_metadata_search_context(connection, item_id))
        .collect()
}

pub fn list_metadata_repair_contexts(
    connection: &Connection,
    limit: i64,
) -> Result<Vec<MetadataSearchContext>, String> {
    let limit = limit.clamp(1, 500);
    let mut statement = connection
        .prepare(
            r##"
            SELECT media_item.id
            FROM media_item
            INNER JOIN media_file ON media_file.media_item_id = media_item.id
                AND media_file.scan_status = 'present'
            INNER JOIN metadata_match ON metadata_match.media_item_id = media_item.id
                AND metadata_match.status = 'accepted'
                AND metadata_match.confidence >= 0.88
            WHERE NOT EXISTS (
                SELECT 1 FROM user_override WHERE user_override.media_item_id = media_item.id
            )
            GROUP BY media_item.id
            ORDER BY media_item.updated_at_ms DESC, media_item.id ASC
            LIMIT ?1
            "##,
        )
        .map_err(db_error)?;
    let rows = statement
        .query_map(params![limit], |row| row.get::<_, i64>(0))
        .map_err(db_error)?;
    let item_ids = collect_rows(rows)?;

    let mut contexts = Vec::new();
    for item_id in item_ids {
        let context = get_metadata_search_context(connection, item_id)?;
        let matches = list_metadata_matches(connection, item_id)?;
        let Some(accepted) = matches
            .iter()
            .find(|candidate| candidate.status == "accepted")
        else {
            continue;
        };
        if accepted_match_has_better_stored_local_hint(&context, accepted, &matches) {
            contexts.push(context);
        }
    }
    Ok(contexts)
}

fn accepted_match_has_better_stored_local_hint(
    context: &MetadataSearchContext,
    accepted: &MetadataCandidateDto,
    matches: &[MetadataCandidateDto],
) -> bool {
    let accepted_hint = metadata::candidate_local_hint_score(
        context,
        &accepted.title,
        accepted.original_title.as_deref(),
        accepted.countries.as_deref(),
    );
    let has_close_alternative = matches.iter().any(|candidate| {
        candidate.id != accepted.id
            && candidate.external_id != accepted.external_id
            && candidate.confidence >= accepted.confidence - 0.04
    });
    let better_local_candidate = matches.iter().any(|candidate| {
        candidate.id != accepted.id
            && candidate.external_id != accepted.external_id
            && candidate.confidence >= accepted.confidence - 0.04
            && metadata::candidate_local_hint_score(
                context,
                &candidate.title,
                candidate.original_title.as_deref(),
                candidate.countries.as_deref(),
            ) > accepted_hint + 0.02
    });
    better_local_candidate
        || (has_close_alternative
            && metadata::accepted_match_needs_local_hint_repair(context, accepted, matches))
}

pub fn record_metadata_scan_state(
    connection: &Connection,
    media_item_id: i64,
    status: &str,
    candidate_count: i64,
    last_error: Option<&str>,
) -> Result<(), String> {
    let now = now_ms();
    let failure_increment = i64::from(status == "failed" || status == "deferred");
    connection
        .execute(
            r##"
            INSERT INTO metadata_scan_state (
                media_item_id, last_scanned_at_ms, status, candidate_count, failure_count, last_error
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            ON CONFLICT(media_item_id) DO UPDATE SET
                last_scanned_at_ms = excluded.last_scanned_at_ms,
                status = excluded.status,
                candidate_count = excluded.candidate_count,
                failure_count = CASE
                    WHEN excluded.status IN ('failed', 'deferred') THEN metadata_scan_state.failure_count + 1
                    ELSE 0
                END,
                last_error = excluded.last_error
            "##,
            params![
                media_item_id,
                now,
                status,
                candidate_count,
                failure_increment,
                last_error
            ],
        )
        .map_err(db_error)?;
    Ok(())
}

pub fn enqueue_metadata_jobs(
    connection: &Connection,
    limit: i64,
    priority: i64,
    retry_after_ms: i64,
) -> Result<i64, String> {
    let limit = limit.clamp(1, 500);
    let mut contexts = list_auto_metadata_contexts(connection, limit, retry_after_ms)?;
    let remaining = limit.saturating_sub(contexts.len() as i64);
    if remaining > 0 {
        for context in list_metadata_repair_contexts(connection, remaining)? {
            if !contexts
                .iter()
                .any(|existing| existing.media_item_id == context.media_item_id)
            {
                contexts.push(context);
            }
        }
    }
    let now = now_ms();
    let mut queued = 0_i64;
    for context in contexts {
        let changed = connection
            .execute(
                r##"
                INSERT INTO metadata_job (
                    media_item_id, job_kind, priority, status, attempt_count, next_run_at_ms,
                    last_error, created_at_ms, updated_at_ms
                )
                VALUES (?1, 'search', ?2, 'queued', 0, 0, NULL, ?3, ?3)
                ON CONFLICT(media_item_id, job_kind) DO UPDATE SET
                    priority = MAX(metadata_job.priority, excluded.priority),
                    status = CASE
                        WHEN metadata_job.status IN ('failed', 'cancelled', 'completed') THEN 'queued'
                        ELSE metadata_job.status
                    END,
                    next_run_at_ms = CASE
                        WHEN metadata_job.status IN ('failed', 'cancelled', 'completed') THEN 0
                        ELSE metadata_job.next_run_at_ms
                    END,
                    updated_at_ms = excluded.updated_at_ms
                WHERE metadata_job.status IN ('queued', 'failed', 'cancelled', 'completed')
                "##,
                params![context.media_item_id, priority, now],
            )
            .map_err(db_error)?;
        if changed > 0 {
            queued += 1;
        }
    }
    Ok(queued)
}

pub fn enqueue_missing_artwork_metadata_jobs(
    connection: &Connection,
    limit: i64,
    priority: i64,
) -> Result<i64, String> {
    let now = now_ms();
    connection
        .execute(
            r##"
            INSERT INTO metadata_job (
                media_item_id, job_kind, priority, status, attempt_count, next_run_at_ms,
                last_error, created_at_ms, updated_at_ms
            )
            SELECT metadata_match.media_item_id, 'search', ?1, 'queued', 0, 0, NULL, ?2, ?2
            FROM metadata_match
            JOIN media_item ON media_item.id = metadata_match.media_item_id
            WHERE metadata_match.status = 'accepted'
                AND (
                    (
                        metadata_match.payload_json LIKE '%"posterUrl"%'
                        AND metadata_match.payload_json LIKE '%http%'
                        AND NOT EXISTS (
                            SELECT 1 FROM artwork
                            WHERE artwork.media_item_id = metadata_match.media_item_id
                                AND artwork.kind = 'poster'
                                AND artwork.selected = 1
                        )
                    )
                    OR (
                        (
                            metadata_match.payload_json LIKE '%"backdropUrl"%'
                            OR metadata_match.payload_json LIKE '%"extraBackdropUrls"%'
                        )
                        AND metadata_match.provider = 'tmdb'
                        AND metadata_match.payload_json LIKE '%http%'
                        AND NOT EXISTS (
                            SELECT 1 FROM artwork
                            WHERE artwork.media_item_id = metadata_match.media_item_id
                                AND artwork.kind IN ('backdrop', 'fanart')
                                AND artwork.selected = 1
                        )
                    )
                )
            ORDER BY media_item.updated_at_ms DESC, metadata_match.created_at_ms DESC
            LIMIT ?3
            ON CONFLICT(media_item_id, job_kind) DO UPDATE SET
                priority = MAX(metadata_job.priority, excluded.priority),
                status = 'queued',
                next_run_at_ms = 0,
                updated_at_ms = excluded.updated_at_ms
            WHERE metadata_job.status IN ('queued', 'completed', 'failed', 'cancelled')
            "##,
            params![priority, now, limit.clamp(1, 500)],
        )
        .map(|count| count as i64)
        .map_err(db_error)
}

pub fn clear_loose_bangumi_backdrops(connection: &Connection) -> Result<i64, String> {
    connection
        .execute(
            r##"
            UPDATE artwork
            SET selected = 0
            WHERE selected = 1
                AND kind IN ('backdrop', 'fanart')
                AND source = 'bangumi'
                AND media_item_id IN (
                    SELECT media_item_id
                    FROM metadata_match
                    WHERE status = 'accepted'
                        AND provider = 'bangumi'
                        AND payload_json LIKE '%image.tmdb.org%'
                )
            "##,
            [],
        )
        .map(|count| count as i64)
        .map_err(db_error)
}

pub fn repair_existing_local_hint_matches(connection: &mut Connection) -> Result<i64, String> {
    let item_ids = {
        let mut statement = connection
            .prepare(
                r##"
                SELECT media_item.id
                FROM media_item
                INNER JOIN media_file ON media_file.media_item_id = media_item.id
                    AND media_file.scan_status = 'present'
                INNER JOIN metadata_match ON metadata_match.media_item_id = media_item.id
                    AND metadata_match.status = 'accepted'
                    AND metadata_match.confidence >= 0.88
                WHERE NOT EXISTS (
                    SELECT 1 FROM user_override WHERE user_override.media_item_id = media_item.id
                )
                GROUP BY media_item.id
                ORDER BY media_item.updated_at_ms DESC, media_item.id ASC
                LIMIT 500
                "##,
            )
            .map_err(db_error)?;
        let rows = statement
            .query_map([], |row| row.get::<_, i64>(0))
            .map_err(db_error)?;
        collect_rows(rows)?
    };
    let mut repaired = 0_i64;
    for item_id in item_ids {
        let context = get_metadata_search_context(connection, item_id)?;
        let matches = list_metadata_matches(connection, context.media_item_id)?;
        let Some(accepted) = matches
            .iter()
            .find(|candidate| candidate.status == "accepted")
        else {
            continue;
        };
        let accepted_needs_repair =
            accepted_match_has_better_stored_local_hint(&context, accepted, &matches);
        if !accepted_needs_repair {
            continue;
        }
        let mut candidates = matches
            .iter()
            .filter(|candidate| {
                candidate.id != accepted.id && candidate.confidence >= accepted.confidence - 0.04
            })
            .collect::<Vec<_>>();
        candidates.sort_by(|a, b| {
            let a_hint = metadata::candidate_local_hint_score(
                &context,
                &a.title,
                a.original_title.as_deref(),
                a.countries.as_deref(),
            );
            let b_hint = metadata::candidate_local_hint_score(
                &context,
                &b.title,
                b.original_title.as_deref(),
                b.countries.as_deref(),
            );
            b_hint
                .partial_cmp(&a_hint)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    b.confidence
                        .partial_cmp(&a.confidence)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
        });
        let Some(best) = candidates.first() else {
            continue;
        };
        if let Some(match_id) = best.id {
            apply_metadata_match_automatic(connection, match_id)?;
            record_metadata_scan_state(
                connection,
                context.media_item_id,
                "applied",
                matches.len() as i64,
                None,
            )?;
            repaired += 1;
        }
    }
    Ok(repaired)
}

pub fn reset_running_metadata_jobs(connection: &Connection) -> Result<i64, String> {
    let now = now_ms();
    connection
        .execute(
            r##"
            UPDATE metadata_job
            SET status = 'queued', next_run_at_ms = 0, updated_at_ms = ?1
            WHERE status = 'running'
            "##,
            params![now],
        )
        .map(|count| count as i64)
        .map_err(db_error)
}

pub fn take_next_metadata_job(
    connection: &mut Connection,
) -> Result<Option<MetadataJobDto>, String> {
    let now = now_ms();
    let job = connection
        .query_row(
            r##"
            SELECT id, media_item_id, attempt_count
            FROM metadata_job
            WHERE status = 'queued' AND next_run_at_ms <= ?1
            ORDER BY priority DESC, created_at_ms ASC
            LIMIT 1
            "##,
            params![now],
            |row| {
                Ok(MetadataJobDto {
                    id: row.get(0)?,
                    media_item_id: row.get(1)?,
                    attempt_count: row.get(2)?,
                })
            },
        )
        .optional()
        .map_err(db_error)?;

    if let Some(job) = job {
        connection
            .execute(
                r##"
                UPDATE metadata_job
                SET status = 'running', attempt_count = attempt_count + 1, updated_at_ms = ?1
                WHERE id = ?2
                "##,
                params![now, job.id],
            )
            .map_err(db_error)?;
        Ok(Some(job))
    } else {
        Ok(None)
    }
}

pub fn finish_metadata_job(
    connection: &Connection,
    job_id: i64,
    status: &str,
    last_error: Option<&str>,
) -> Result<(), String> {
    let now = now_ms();
    let next_run_at = if status == "failed" {
        now.saturating_add(24 * 60 * 60 * 1000)
    } else {
        0
    };
    connection
        .execute(
            r##"
            UPDATE metadata_job
            SET status = ?1, next_run_at_ms = ?2, last_error = ?3, updated_at_ms = ?4
            WHERE id = ?5
            "##,
            params![status, next_run_at, last_error, now, job_id],
        )
        .map_err(db_error)?;
    Ok(())
}

pub fn defer_metadata_job(
    connection: &Connection,
    job_id: i64,
    retry_after_ms: i64,
    last_error: Option<&str>,
) -> Result<(), String> {
    let now = now_ms();
    connection
        .execute(
            r##"
            UPDATE metadata_job
            SET status = 'queued', next_run_at_ms = ?1, last_error = ?2, updated_at_ms = ?3
            WHERE id = ?4
            "##,
            params![
                now.saturating_add(retry_after_ms.max(60_000)),
                last_error,
                now,
                job_id
            ],
        )
        .map_err(db_error)?;
    Ok(())
}

pub fn metadata_job_counts(connection: &mut Connection) -> Result<(i64, i64, i64, i64), String> {
    let now = now_ms();
    let queued = connection
        .query_row(
            "SELECT COUNT(*) FROM metadata_job WHERE status = 'queued' AND next_run_at_ms <= ?1",
            params![now],
            |row| row.get::<_, i64>(0),
        )
        .map_err(db_error)?;
    let running = connection
        .query_row(
            "SELECT COUNT(*) FROM metadata_job WHERE status = 'running'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .map_err(db_error)?;
    let completed = connection
        .query_row(
            "SELECT COUNT(*) FROM metadata_job WHERE status = 'completed'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .map_err(db_error)?;
    let failed = connection
        .query_row(
            "SELECT COUNT(*) FROM metadata_job WHERE status = 'failed'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .map_err(db_error)?;
    Ok((queued, running, completed, failed))
}

pub fn metadata_job_deferred_count(connection: &mut Connection) -> Result<i64, String> {
    let now = now_ms();
    connection
        .query_row(
            "SELECT COUNT(*) FROM metadata_job WHERE status = 'queued' AND next_run_at_ms > ?1",
            params![now],
            |row| row.get::<_, i64>(0),
        )
        .map_err(db_error)
}

pub fn metadata_job_progress_counts(
    connection: &mut Connection,
) -> Result<(i64, i64, i64, i64, i64), String> {
    let (queued_due, running, completed, failed) = metadata_job_counts(connection)?;
    let deferred = metadata_job_deferred_count(connection)?;
    Ok((queued_due, running, completed, failed, deferred))
}

pub fn list_artwork_assets_for_item(
    connection: &Connection,
    media_item_id: i64,
) -> Result<Vec<ArtworkAssetDto>, String> {
    let mut statement = connection
        .prepare(
            r##"
            SELECT id, media_item_id, kind, source, path, selected, created_at_ms
            FROM artwork
            WHERE media_item_id = ?1
                AND kind IN ('backdrop', 'fanart', 'thumbnail', 'poster')
            ORDER BY
                selected DESC,
                CASE kind
                    WHEN 'backdrop' THEN 0
                    WHEN 'fanart' THEN 1
                    WHEN 'thumbnail' THEN 2
                    WHEN 'poster' THEN 3
                    ELSE 4
                END,
                CASE source
                    WHEN 'local' THEN 0
                    WHEN 'manual' THEN 1
                    WHEN 'tmdb' THEN 2
                    WHEN 'bangumi' THEN 3
                    ELSE 4
                END,
                created_at_ms DESC,
                id DESC
            LIMIT 80
            "##,
        )
        .map_err(db_error)?;

    let rows = statement
        .query_map(params![media_item_id], |row| {
            let kind: String = row.get(2)?;
            let source: String = row.get(3)?;
            let path: String = row.get(4)?;
            let role = if kind == "poster" { "poster" } else { "wide" }.to_string();
            Ok(ArtworkAssetDto {
                id: row.get(0)?,
                media_item_id: row.get(1)?,
                kind: kind.clone(),
                source: source.clone(),
                path,
                selected: row.get::<_, i64>(5)? == 1,
                created_at_ms: row.get(6)?,
                role,
                display_name: format!(
                    "{} / {}",
                    artwork_source_label(&source),
                    artwork_kind_label(&kind)
                ),
            })
        })
        .map_err(db_error)?;

    collect_rows(rows)
}

fn artwork_kind_label(kind: &str) -> &'static str {
    match kind {
        "poster" => "Poster",
        "fanart" => "Fanart",
        "backdrop" => "Backdrop",
        "thumbnail" => "Still",
        _ => "Artwork",
    }
}

fn artwork_source_label(source: &str) -> &'static str {
    match source {
        "local" => "Local",
        "manual" => "Manual",
        "tmdb" => "TMDB",
        "bangumi" => "Bangumi",
        "generated" => "Generated",
        _ => "Artwork",
    }
}

pub fn list_metadata_matches(
    connection: &Connection,
    media_item_id: i64,
) -> Result<Vec<MetadataCandidateDto>, String> {
    let mut statement = connection
        .prepare(
            r##"
            SELECT id, media_item_id, provider, external_id, title, year, confidence, status, payload_json
            FROM metadata_match
            WHERE media_item_id = ?1
            ORDER BY confidence DESC, created_at_ms DESC, id DESC
            LIMIT 40
            "##,
        )
        .map_err(db_error)?;
    let rows = statement
        .query_map(params![media_item_id], |row| {
            let id = row.get::<_, i64>(0)?;
            let media_item_id = row.get::<_, i64>(1)?;
            let provider = row.get::<_, String>(2)?;
            let external_id = row.get::<_, String>(3)?;
            let title = row.get::<_, String>(4)?;
            let year = row.get::<_, Option<i64>>(5)?;
            let confidence = row.get::<_, f64>(6)?;
            let status = row.get::<_, String>(7)?;
            let payload_json = row.get::<_, Option<String>>(8)?;
            let mut candidate = payload_json
                .as_deref()
                .and_then(|payload| serde_json::from_str::<MetadataCandidateDto>(payload).ok())
                .unwrap_or_else(|| MetadataCandidateDto {
                    id: Some(id),
                    media_item_id,
                    provider: provider.clone(),
                    external_id: external_id.clone(),
                    media_type: "unknown".to_string(),
                    title: title.clone(),
                    original_title: None,
                    year,
                    overview: None,
                    rating: None,
                    countries: None,
                    genres: None,
                    duration_ms: None,
                    poster_url: None,
                    backdrop_url: None,
                    cached_poster_path: None,
                    cached_backdrop_path: None,
                    extra_backdrop_urls: Vec::new(),
                    confidence,
                    status: status.clone(),
                    failure_reason: None,
                });
            candidate.id = Some(id);
            candidate.media_item_id = media_item_id;
            candidate.provider = provider;
            candidate.external_id = external_id;
            candidate.title = title;
            candidate.year = year.or(candidate.year);
            candidate.confidence = confidence;
            candidate.status = status;
            Ok(candidate)
        })
        .map_err(db_error)?;

    collect_rows(rows)
}

pub fn best_metadata_candidate_id(
    connection: &Connection,
    media_item_id: i64,
) -> Result<Option<i64>, String> {
    let context = get_metadata_search_context(connection, media_item_id)?;
    let mut candidates = list_metadata_matches(connection, media_item_id)?
        .into_iter()
        .filter(|candidate| candidate.status == "candidate")
        .collect::<Vec<_>>();
    candidates.sort_by(|a, b| {
        let confidence_delta = (a.confidence - b.confidence).abs();
        if confidence_delta <= 0.04 {
            let a_hint = metadata::candidate_local_hint_score(
                &context,
                &a.title,
                a.original_title.as_deref(),
                a.countries.as_deref(),
            );
            let b_hint = metadata::candidate_local_hint_score(
                &context,
                &b.title,
                b.original_title.as_deref(),
                b.countries.as_deref(),
            );
            let hint_order = b_hint
                .partial_cmp(&a_hint)
                .unwrap_or(std::cmp::Ordering::Equal);
            if hint_order != std::cmp::Ordering::Equal {
                return hint_order;
            }
        }
        b.confidence
            .partial_cmp(&a.confidence)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.id.unwrap_or(i64::MAX).cmp(&b.id.unwrap_or(i64::MAX)))
    });
    Ok(candidates.first().and_then(|candidate| candidate.id))
}

pub fn selected_artwork_exists(
    connection: &Connection,
    media_item_id: i64,
    kind: &str,
) -> Result<bool, String> {
    let exists = if kind == "backdrop" || kind == "fanart" {
        connection.query_row(
            r##"
            SELECT EXISTS(
                SELECT 1 FROM artwork
                WHERE media_item_id = ?1
                    AND kind IN ('backdrop', 'fanart')
                    AND selected = 1
            )
            "##,
            params![media_item_id],
            |row| row.get::<_, i64>(0),
        )
    } else {
        connection.query_row(
            r##"
            SELECT EXISTS(
                SELECT 1 FROM artwork
                WHERE media_item_id = ?1
                    AND kind = ?2
                    AND selected = 1
            )
            "##,
            params![media_item_id, kind],
            |row| row.get::<_, i64>(0),
        )
    }
    .map_err(db_error)?;
    Ok(exists != 0)
}

pub fn ignore_metadata_match(
    connection: &Connection,
    metadata_match_id: i64,
) -> Result<(), String> {
    connection
        .execute(
            "UPDATE metadata_match SET status = 'ignored' WHERE id = ?1",
            params![metadata_match_id],
        )
        .map_err(db_error)?;
    Ok(())
}

pub fn update_metadata_match_cached_artwork(
    connection: &Connection,
    metadata_match_id: i64,
    kind: &str,
    local_path: &str,
) -> Result<(), String> {
    let row = connection
        .query_row(
            "SELECT media_item_id, payload_json FROM metadata_match WHERE id = ?1",
            params![metadata_match_id],
            |row| {
                Ok((
                    row.get::<_, Option<i64>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                ))
            },
        )
        .optional()
        .map_err(db_error)?;

    let Some((_media_item_id, payload_json)) = row else {
        return Ok(());
    };
    let Some(payload_json) = payload_json else {
        return Ok(());
    };

    let mut candidate: MetadataCandidateDto =
        serde_json::from_str(&payload_json).map_err(|error| format!("Database error: {error}"))?;
    if kind == "backdrop" || kind == "fanart" {
        candidate.cached_backdrop_path = Some(local_path.to_string());
    } else {
        candidate.cached_poster_path = Some(local_path.to_string());
    }
    let next_payload = serde_json::to_string(&candidate)
        .map_err(|error| format!("Serialize metadata candidate failed: {error}"))?;
    connection
        .execute(
            "UPDATE metadata_match SET payload_json = ?1 WHERE id = ?2",
            params![next_payload, metadata_match_id],
        )
        .map_err(db_error)?;
    Ok(())
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagementItemDto {
    pub item: MediaItemDto,
    pub candidate_count: i64,
    pub accepted_count: i64,
    pub ignored_count: i64,
    pub best_candidate: Option<MetadataCandidateDto>,
    pub sample_file_path: Option<String>,
}

#[allow(clippy::too_many_arguments)]
pub fn list_management_items(
    connection: &Connection,
    query: Option<String>,
    status: Option<String>,
    media_type: Option<String>,
    limit: Option<i64>,
) -> Result<Vec<ManagementItemDto>, String> {
    let mut items = list_media_items_filtered(
        connection,
        query,
        media_type,
        None,
        None,
        None,
        Some("recent".to_string()),
        Some(false),
        Some(false),
        limit.or(Some(300)),
    )?;
    let status = status.unwrap_or_else(|| "all".to_string());
    let mut values = Vec::new();

    for item in items.drain(..) {
        let (candidate_count, accepted_count, ignored_count) =
            metadata_status_counts(connection, item.id)?;
        let best_candidate = list_metadata_matches(connection, item.id)?
            .into_iter()
            .next();
        let sample_file_path = first_file_path_for_item(connection, item.id)?;
        let include = match status.as_str() {
            "pending" => item.media_type == "unknown" || candidate_count > 0,
            "unmatched" => {
                item.media_type == "unknown" && candidate_count == 0 && accepted_count == 0
            }
            "accepted" => accepted_count > 0,
            "ignored" => ignored_count > 0,
            _ => true,
        };
        if include {
            values.push(ManagementItemDto {
                item,
                candidate_count,
                accepted_count,
                ignored_count,
                best_candidate,
                sample_file_path,
            });
        }
    }

    Ok(values)
}

pub fn apply_metadata_match(
    connection: &mut Connection,
    metadata_match_id: i64,
) -> Result<MediaItemDto, String> {
    apply_metadata_match_with_overrides(connection, metadata_match_id, true, false)
}

pub fn apply_metadata_match_automatic(
    connection: &mut Connection,
    metadata_match_id: i64,
) -> Result<MediaItemDto, String> {
    let applied = apply_metadata_match_with_overrides(connection, metadata_match_id, false, false)?;
    let kept_items = repair_duplicate_accepted_metadata_items(connection, Some(applied.id))?;
    if kept_items.iter().any(|item_id| *item_id == applied.id) {
        load_media_item_by_id(connection, applied.id)
    } else {
        Ok(applied)
    }
}

fn apply_metadata_match_with_overrides(
    connection: &mut Connection,
    metadata_match_id: i64,
    write_overrides: bool,
    select_remote_artwork: bool,
) -> Result<MediaItemDto, String> {
    let candidate = get_metadata_candidate_by_id(connection, metadata_match_id)?;
    let media_item_id = candidate.media_item_id;
    let now = now_ms();
    let tx = connection.transaction().map_err(db_error)?;
    let media_type = normalized_media_type(&candidate.media_type);

    tx.execute(
        r##"
        UPDATE media_item
        SET type = ?1, title = ?2, original_title = ?3, year = ?4, overview = ?5,
            rating = ?6, countries = ?7, genres = ?8, duration_ms = ?9, updated_at_ms = ?10
        WHERE id = ?11
        "##,
        params![
            media_type,
            candidate.title,
            candidate.original_title,
            candidate.year,
            candidate.overview,
            candidate.rating,
            candidate.countries,
            candidate.genres,
            candidate.duration_ms,
            now,
            media_item_id
        ],
    )
    .map_err(db_error)?;

    if write_overrides {
        insert_override(&tx, media_item_id, "type", media_type, now)?;
        insert_override(&tx, media_item_id, "title", &candidate.title, now)?;
        insert_optional_override(
            &tx,
            media_item_id,
            "original_title",
            candidate.original_title.as_deref(),
            now,
        )?;
        insert_optional_override(
            &tx,
            media_item_id,
            "year",
            candidate.year.map(|value| value.to_string()).as_deref(),
            now,
        )?;
        insert_optional_override(
            &tx,
            media_item_id,
            "overview",
            candidate.overview.as_deref(),
            now,
        )?;
        insert_optional_override(
            &tx,
            media_item_id,
            "rating",
            candidate.rating.map(|value| value.to_string()).as_deref(),
            now,
        )?;
        insert_optional_override(
            &tx,
            media_item_id,
            "countries",
            candidate.countries.as_deref(),
            now,
        )?;
        insert_optional_override(
            &tx,
            media_item_id,
            "genres",
            candidate.genres.as_deref(),
            now,
        )?;
    }

    let poster_path = if select_remote_artwork {
        candidate
            .cached_poster_path
            .as_deref()
            .or(candidate.poster_url.as_deref())
    } else {
        candidate.cached_poster_path.as_deref()
    };
    if let Some(path) = poster_path {
        select_artwork(&tx, media_item_id, "poster", &candidate.provider, path, now)?;
    }
    let backdrop_path = if select_remote_artwork {
        safe_candidate_backdrop_path(&candidate)
    } else {
        safe_cached_backdrop_path(&candidate)
    };
    if let Some(path) = backdrop_path {
        select_artwork(
            &tx,
            media_item_id,
            "backdrop",
            &candidate.provider,
            path,
            now,
        )?;
    }

    tx.execute(
        "UPDATE metadata_match SET status = 'rejected' WHERE media_item_id = ?1 AND status IN ('candidate', 'accepted') AND id <> ?2",
        params![media_item_id, metadata_match_id],
    )
    .map_err(db_error)?;
    tx.execute(
        "UPDATE metadata_match SET status = 'accepted' WHERE id = ?1",
        params![metadata_match_id],
    )
    .map_err(db_error)?;
    tx.commit().map_err(db_error)?;
    load_media_item_by_id(connection, media_item_id)
}

fn safe_candidate_backdrop_path(candidate: &MetadataCandidateDto) -> Option<&str> {
    safe_cached_backdrop_path(candidate).or_else(|| {
        candidate
            .backdrop_url
            .as_deref()
            .filter(|url| candidate.provider == "tmdb" || !url.contains("image.tmdb.org"))
    })
}

fn safe_cached_backdrop_path(candidate: &MetadataCandidateDto) -> Option<&str> {
    candidate
        .cached_backdrop_path
        .as_deref()
        .filter(|_| candidate.provider == "tmdb")
}

#[allow(clippy::too_many_arguments)]
pub fn update_media_item_manual(
    connection: &mut Connection,
    media_item_id: i64,
    media_type: String,
    title: String,
    original_title: Option<String>,
    year: Option<i64>,
    overview: Option<String>,
    rating: Option<f64>,
    countries: Option<String>,
    genres: Option<String>,
    poster_path: Option<String>,
    backdrop_path: Option<String>,
) -> Result<MediaItemDto, String> {
    let media_type = normalized_media_type(&media_type).to_string();
    let title = title.trim().to_string();
    if title.is_empty() {
        return Err("Title cannot be empty.".to_string());
    }
    let original_title = normalize_optional_text(original_title);
    let overview = normalize_optional_text(overview);
    let countries = normalize_optional_text(countries);
    let genres = normalize_optional_text(genres);
    let poster_path = normalize_optional_text(poster_path);
    let backdrop_path = normalize_optional_text(backdrop_path);
    let now = now_ms();
    let tx = connection.transaction().map_err(db_error)?;

    tx.execute(
        r##"
        UPDATE media_item
        SET type = ?1, title = ?2, original_title = ?3, year = ?4, overview = ?5,
            rating = ?6, countries = ?7, genres = ?8, updated_at_ms = ?9
        WHERE id = ?10
        "##,
        params![
            media_type,
            title,
            original_title,
            year,
            overview,
            rating,
            countries,
            genres,
            now,
            media_item_id
        ],
    )
    .map_err(db_error)?;

    insert_override(&tx, media_item_id, "type", &media_type, now)?;
    insert_override(&tx, media_item_id, "title", &title, now)?;
    insert_optional_override(
        &tx,
        media_item_id,
        "original_title",
        original_title.as_deref(),
        now,
    )?;
    insert_optional_override(
        &tx,
        media_item_id,
        "year",
        year.map(|value| value.to_string()).as_deref(),
        now,
    )?;
    insert_optional_override(&tx, media_item_id, "overview", overview.as_deref(), now)?;
    insert_optional_override(
        &tx,
        media_item_id,
        "rating",
        rating.map(|value| value.to_string()).as_deref(),
        now,
    )?;
    insert_optional_override(&tx, media_item_id, "countries", countries.as_deref(), now)?;
    insert_optional_override(&tx, media_item_id, "genres", genres.as_deref(), now)?;

    if let Some(path) = poster_path {
        select_artwork(&tx, media_item_id, "poster", "manual", &path, now)?;
        insert_override(&tx, media_item_id, "poster", &path, now)?;
    }
    if let Some(path) = backdrop_path {
        select_artwork(&tx, media_item_id, "backdrop", "manual", &path, now)?;
        insert_override(&tx, media_item_id, "backdrop", &path, now)?;
    }

    tx.commit().map_err(db_error)?;
    load_media_item_by_id(connection, media_item_id)
}

pub fn set_media_item_type(
    connection: &mut Connection,
    media_item_id: i64,
    media_type: String,
) -> Result<MediaItemDto, String> {
    let current = load_media_item_by_id(connection, media_item_id)?;
    update_media_item_manual(
        connection,
        media_item_id,
        media_type,
        current.title,
        current.original_title,
        current.year,
        current.overview,
        current.rating,
        current.countries,
        current.genres,
        current.poster_path,
        current.backdrop_path,
    )
}

pub fn set_metadata_match_status(
    connection: &Connection,
    metadata_match_id: i64,
    status: String,
) -> Result<(), String> {
    let status = match status.as_str() {
        "candidate" | "accepted" | "rejected" | "ignored" => status,
        _ => return Err("Invalid metadata match status.".to_string()),
    };
    connection
        .execute(
            "UPDATE metadata_match SET status = ?1 WHERE id = ?2",
            params![status, metadata_match_id],
        )
        .map(|_| ())
        .map_err(db_error)
}

pub fn restore_automatic_artwork(
    connection: &Connection,
    media_item_id: i64,
    kind: String,
) -> Result<(), String> {
    let kind = if kind == "backdrop" || kind == "fanart" {
        "backdrop"
    } else {
        "poster"
    };
    let candidate_path: Option<String> = connection
        .query_row(
            r##"
        SELECT path FROM artwork
        WHERE media_item_id = ?1 AND kind = ?2 AND source <> 'manual'
        ORDER BY created_at_ms DESC, id DESC LIMIT 1
        "##,
            params![media_item_id, kind],
            |row| row.get(0),
        )
        .optional()
        .map_err(db_error)?;
    let Some(path) = candidate_path else {
        return Ok(());
    };
    connection
        .execute(
            "UPDATE artwork SET selected = 0 WHERE media_item_id = ?1 AND kind = ?2",
            params![media_item_id, kind],
        )
        .map_err(db_error)?;
    connection
        .execute(
            "UPDATE artwork SET selected = 1 WHERE media_item_id = ?1 AND kind = ?2 AND path = ?3 AND source <> 'manual'",
            params![media_item_id, kind, path],
        )
        .map(|_| ())
        .map_err(db_error)
}

pub fn merge_media_items(
    connection: &mut Connection,
    source_item_id: i64,
    target_item_id: i64,
) -> Result<MediaItemDto, String> {
    if source_item_id == target_item_id {
        return Err("Source and target cannot be the same item.".to_string());
    }
    let now = now_ms();
    let tx = connection.transaction().map_err(db_error)?;
    tx.execute(
        "UPDATE media_file SET media_item_id = ?1 WHERE media_item_id = ?2",
        params![target_item_id, source_item_id],
    )
    .map_err(db_error)?;
    tx.execute(
        "UPDATE artwork SET media_item_id = ?1, selected = 0 WHERE media_item_id = ?2",
        params![target_item_id, source_item_id],
    )
    .map_err(db_error)?;
    tx.execute(
        "UPDATE metadata_match SET media_item_id = ?1 WHERE media_item_id = ?2",
        params![target_item_id, source_item_id],
    )
    .map_err(db_error)?;
    tx.execute(
        "DELETE FROM episode WHERE media_item_id = ?1",
        params![source_item_id],
    )
    .map_err(db_error)?;
    tx.execute(
        "DELETE FROM media_item WHERE id = ?1",
        params![source_item_id],
    )
    .map_err(db_error)?;
    tx.execute(
        "UPDATE media_item SET updated_at_ms = ?1 WHERE id = ?2",
        params![now, target_item_id],
    )
    .map_err(db_error)?;
    tx.commit().map_err(db_error)?;
    load_media_item_by_id(connection, target_item_id)
}

pub fn repair_duplicate_accepted_metadata_items(
    connection: &mut Connection,
    preferred_item_id: Option<i64>,
) -> Result<Vec<i64>, String> {
    let groups = {
        let mut statement = connection
            .prepare(
                r##"
                SELECT metadata_match.provider, metadata_match.external_id, media_item.type
                FROM metadata_match
                INNER JOIN media_item ON media_item.id = metadata_match.media_item_id
                WHERE metadata_match.status = 'accepted'
                    AND metadata_match.external_id <> ''
                GROUP BY metadata_match.provider, metadata_match.external_id, media_item.type
                HAVING COUNT(DISTINCT media_item.id) > 1
                "##,
            )
            .map_err(db_error)?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(db_error)?;
        collect_rows(rows)?
    };

    let mut kept_items = Vec::new();
    for (provider, external_id, media_type) in groups {
        let mut members = {
            let mut statement = connection
                .prepare(
                    r##"
                    SELECT media_item.id,
                        COUNT(media_file.id) AS file_count,
                        EXISTS(SELECT 1 FROM user_override WHERE user_override.media_item_id = media_item.id) AS has_override
                    FROM media_item
                    INNER JOIN metadata_match ON metadata_match.media_item_id = media_item.id
                        AND metadata_match.status = 'accepted'
                        AND metadata_match.provider = ?1
                        AND metadata_match.external_id = ?2
                    LEFT JOIN media_file ON media_file.media_item_id = media_item.id
                        AND media_file.scan_status = 'present'
                    WHERE media_item.type = ?3
                    GROUP BY media_item.id
                    ORDER BY file_count DESC, media_item.id ASC
                    "##,
                )
                .map_err(db_error)?;
            let rows = statement
                .query_map(params![provider, external_id, media_type], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)? != 0,
                    ))
                })
                .map_err(db_error)?;
            collect_rows(rows)?
        };
        if members.len() < 2 {
            continue;
        }
        let keep_id = preferred_item_id
            .filter(|preferred| members.iter().any(|(id, _, _)| id == preferred))
            .unwrap_or(members[0].0);
        kept_items.push(keep_id);
        for (source_id, _, has_override) in members.drain(..) {
            if source_id == keep_id || has_override {
                continue;
            }
            let _ = merge_media_items(connection, source_id, keep_id)?;
        }
    }
    Ok(kept_items)
}

pub fn split_media_file_to_new_item(
    connection: &mut Connection,
    media_file_path: String,
) -> Result<MediaItemDto, String> {
    let (media_file_id, title, kind_guess, year) = connection
        .query_row(
            "SELECT id, title, kind_guess, year FROM media_file WHERE path = ?1",
            params![media_file_path],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<i64>>(3)?,
                ))
            },
        )
        .optional()
        .map_err(db_error)?
        .ok_or_else(|| "Media file not found.".to_string())?;
    let now = now_ms();
    let tx = connection.transaction().map_err(db_error)?;
    tx.execute(
        r##"
        INSERT INTO media_item (type, identity_key, title, original_title, year, overview, rating, countries, genres, created_at_ms, updated_at_ms)
        VALUES (?1, ?2, ?3, NULL, ?4, NULL, NULL, NULL, NULL, ?5, ?5)
        "##,
        params![normalized_media_type(&kind_guess), format!("split:{}:{}", media_file_id, now), title, year, now],
    ).map_err(db_error)?;
    let new_item_id = tx.last_insert_rowid();
    tx.execute(
        "UPDATE media_file SET media_item_id = ?1 WHERE id = ?2",
        params![new_item_id, media_file_id],
    )
    .map_err(db_error)?;
    tx.commit().map_err(db_error)?;
    load_media_item_by_id(connection, new_item_id)
}

pub fn ignore_media_file(connection: &Connection, media_file_path: String) -> Result<(), String> {
    connection
        .execute(
            "UPDATE media_file SET scan_status = 'ignored' WHERE path = ?1",
            params![media_file_path],
        )
        .map(|_| ())
        .map_err(db_error)
}

fn load_media_item_by_id(
    connection: &Connection,
    media_item_id: i64,
) -> Result<MediaItemDto, String> {
    list_media_items(connection)?
        .into_iter()
        .find(|item| item.id == media_item_id)
        .ok_or_else(|| "Media item not found.".to_string())
}

pub fn get_metadata_candidate_by_id(
    connection: &Connection,
    metadata_match_id: i64,
) -> Result<MetadataCandidateDto, String> {
    let (media_item_id, provider, external_id, title, year, confidence, status, payload_json) =
        connection
            .query_row(
                r##"
        SELECT media_item_id, provider, external_id, title, year, confidence, status, payload_json
        FROM metadata_match WHERE id = ?1
        "##,
                params![metadata_match_id],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, Option<i64>>(4)?,
                        row.get::<_, f64>(5)?,
                        row.get::<_, String>(6)?,
                        row.get::<_, Option<String>>(7)?,
                    ))
                },
            )
            .optional()
            .map_err(db_error)?
            .ok_or_else(|| "Metadata match not found.".to_string())?;
    let mut candidate = payload_json
        .as_deref()
        .and_then(|payload| serde_json::from_str::<MetadataCandidateDto>(payload).ok())
        .unwrap_or_else(|| MetadataCandidateDto {
            id: Some(metadata_match_id),
            media_item_id,
            provider: provider.clone(),
            external_id: external_id.clone(),
            media_type: "unknown".to_string(),
            title: title.clone(),
            original_title: None,
            year,
            overview: None,
            rating: None,
            countries: None,
            genres: None,
            duration_ms: None,
            poster_url: None,
            backdrop_url: None,
            cached_poster_path: None,
            cached_backdrop_path: None,
            extra_backdrop_urls: Vec::new(),
            confidence,
            status: status.clone(),
            failure_reason: None,
        });
    candidate.id = Some(metadata_match_id);
    candidate.media_item_id = media_item_id;
    candidate.provider = provider;
    candidate.external_id = external_id;
    candidate.title = title;
    candidate.year = year.or(candidate.year);
    candidate.confidence = confidence;
    candidate.status = status;
    Ok(candidate)
}

pub fn list_related_season_items(
    connection: &Connection,
    media_item_id: i64,
) -> Result<Vec<MediaItemDto>, String> {
    let items = list_media_items(connection)?;
    let Some(current) = items.iter().find(|item| item.id == media_item_id) else {
        return Ok(Vec::new());
    };
    let Some(current_key) = current.identity_key.as_deref() else {
        return Ok(vec![current.clone()]);
    };
    let Some(prefix) = season_identity_prefix(current_key) else {
        return Ok(vec![current.clone()]);
    };
    let current_media_type = current.media_type.clone();
    let prefix = prefix.to_string();
    let mut related = items
        .into_iter()
        .filter(|item| {
            item.media_type == current_media_type
                && item
                    .identity_key
                    .as_deref()
                    .and_then(season_identity_prefix)
                    .is_some_and(|item_prefix| item_prefix == prefix.as_str())
        })
        .collect::<Vec<_>>();
    related.sort_by(|a, b| {
        season_number_from_identity(a.identity_key.as_deref())
            .cmp(&season_number_from_identity(b.identity_key.as_deref()))
            .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    Ok(related)
}

fn season_identity_prefix(identity_key: &str) -> Option<&str> {
    let (prefix, suffix) = identity_key.rsplit_once(":s")?;
    if suffix.len() == 2 && suffix.chars().all(|character| character.is_ascii_digit()) {
        Some(prefix)
    } else {
        None
    }
}

fn season_number_from_identity(identity_key: Option<&str>) -> i64 {
    identity_key
        .and_then(|value| value.rsplit_once(":s"))
        .and_then(|(_, suffix)| suffix.parse::<i64>().ok())
        .unwrap_or_default()
}

fn metadata_status_counts(
    connection: &Connection,
    media_item_id: i64,
) -> Result<(i64, i64, i64), String> {
    connection
        .query_row(
            r##"
        SELECT
            SUM(CASE WHEN status = 'candidate' THEN 1 ELSE 0 END),
            SUM(CASE WHEN status = 'accepted' THEN 1 ELSE 0 END),
            SUM(CASE WHEN status = 'ignored' THEN 1 ELSE 0 END)
        FROM metadata_match WHERE media_item_id = ?1
        "##,
            params![media_item_id],
            |row| {
                Ok((
                    row.get::<_, Option<i64>>(0)?.unwrap_or_default(),
                    row.get::<_, Option<i64>>(1)?.unwrap_or_default(),
                    row.get::<_, Option<i64>>(2)?.unwrap_or_default(),
                ))
            },
        )
        .map_err(db_error)
}

fn first_file_path_for_item(
    connection: &Connection,
    media_item_id: i64,
) -> Result<Option<String>, String> {
    connection.query_row("SELECT path FROM media_file WHERE media_item_id = ?1 AND scan_status = 'present' ORDER BY relative_path ASC, file_name ASC LIMIT 1", params![media_item_id], |row| row.get(0)).optional().map_err(db_error)
}

fn insert_override(
    connection: &Connection,
    media_item_id: i64,
    field: &str,
    value: &str,
    now: i64,
) -> Result<(), String> {
    connection.execute("INSERT INTO user_override (media_item_id, media_file_id, field, value, created_at_ms, updated_at_ms) VALUES (?1, NULL, ?2, ?3, ?4, ?4)", params![media_item_id, field, value, now]).map(|_| ()).map_err(db_error)
}

fn insert_optional_override(
    connection: &Connection,
    media_item_id: i64,
    field: &str,
    value: Option<&str>,
    now: i64,
) -> Result<(), String> {
    if let Some(value) = value.filter(|value| !value.trim().is_empty()) {
        insert_override(connection, media_item_id, field, value, now)?;
    }
    Ok(())
}

fn select_artwork(
    connection: &Connection,
    media_item_id: i64,
    kind: &str,
    source: &str,
    path: &str,
    now: i64,
) -> Result<(), String> {
    let kind = if kind == "fanart" { "backdrop" } else { kind };
    connection
        .execute(
            "UPDATE artwork SET selected = 0 WHERE media_item_id = ?1 AND kind = ?2",
            params![media_item_id, kind],
        )
        .map_err(db_error)?;
    let existing_id = connection
        .query_row(
            r##"
            SELECT id FROM artwork
            WHERE media_item_id = ?1
                AND media_file_id IS NULL
                AND kind = ?2
                AND source = ?3
                AND path = ?4
            ORDER BY id ASC
            LIMIT 1
            "##,
            params![media_item_id, kind, source, path],
            |row| row.get::<_, i64>(0),
        )
        .optional()
        .map_err(db_error)?;
    if let Some(existing_id) = existing_id {
        connection
            .execute(
                "UPDATE artwork SET selected = 1 WHERE id = ?1",
                params![existing_id],
            )
            .map(|_| ())
            .map_err(db_error)
    } else {
        connection
            .execute(
                r##"
                INSERT INTO artwork (media_item_id, media_file_id, kind, source, path, width, height, selected, created_at_ms)
                VALUES (?1, NULL, ?2, ?3, ?4, NULL, NULL, 1, ?5)
                "##,
                params![media_item_id, kind, source, path, now],
            )
            .map(|_| ())
            .map_err(db_error)
    }
}

pub fn insert_artwork_asset(
    connection: &Connection,
    media_item_id: i64,
    kind: &str,
    source: &str,
    path: &str,
    selected: bool,
) -> Result<(), String> {
    let kind = if kind == "fanart" { "backdrop" } else { kind };
    if selected {
        return select_artwork(connection, media_item_id, kind, source, path, now_ms());
    }
    let existing_id = connection
        .query_row(
            r##"
            SELECT id FROM artwork
            WHERE media_item_id = ?1
                AND media_file_id IS NULL
                AND kind = ?2
                AND source = ?3
                AND path = ?4
            LIMIT 1
            "##,
            params![media_item_id, kind, source, path],
            |row| row.get::<_, i64>(0),
        )
        .optional()
        .map_err(db_error)?;
    if existing_id.is_some() {
        return Ok(());
    }
    connection
        .execute(
            r##"
            INSERT INTO artwork (media_item_id, media_file_id, kind, source, path, width, height, selected, created_at_ms)
            VALUES (?1, NULL, ?2, ?3, ?4, NULL, NULL, 0, ?5)
            "##,
            params![media_item_id, kind, source, path, now_ms()],
        )
        .map(|_| ())
        .map_err(db_error)
}

fn normalized_media_type(value: &str) -> &str {
    match value {
        "movie" | "series" | "anime" | "unknown" => value,
        _ => "unknown",
    }
}

fn normalize_optional_text(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

pub fn list_personal_sections(connection: &Connection) -> Result<PersonalSectionsDto, String> {
    let items = list_media_items(connection)?;
    let mut continue_watching = items
        .iter()
        .filter(|item| item.watch_state == "watching")
        .cloned()
        .collect::<Vec<_>>();
    continue_watching.sort_by(|a, b| {
        b.last_played_at_ms
            .unwrap_or_default()
            .cmp(&a.last_played_at_ms.unwrap_or_default())
            .then(b.updated_at_ms.cmp(&a.updated_at_ms))
    });

    let mut recently_played = items
        .iter()
        .filter(|item| item.last_played_at_ms.is_some())
        .cloned()
        .collect::<Vec<_>>();
    recently_played.sort_by(|a, b| {
        b.last_played_at_ms
            .unwrap_or_default()
            .cmp(&a.last_played_at_ms.unwrap_or_default())
            .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });

    let mut favorites = items
        .iter()
        .filter(|item| item.is_favorite)
        .cloned()
        .collect::<Vec<_>>();
    favorites.sort_by(|a, b| b.updated_at_ms.cmp(&a.updated_at_ms));

    let mut high_rated = items
        .into_iter()
        .filter(|item| item.rating.unwrap_or_default() >= 8.0)
        .collect::<Vec<_>>();
    high_rated.sort_by(|a, b| {
        b.rating
            .unwrap_or_default()
            .partial_cmp(&a.rating.unwrap_or_default())
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });

    continue_watching.truncate(24);
    recently_played.truncate(24);
    favorites.truncate(24);
    high_rated.truncate(24);

    Ok(PersonalSectionsDto {
        continue_watching,
        recently_played,
        favorites,
        high_rated,
    })
}

pub fn set_favorite(
    connection: &Connection,
    media_item_id: i64,
    favorite: bool,
) -> Result<MediaItemDto, String> {
    let now = now_ms();
    if favorite {
        connection
            .execute(
                r##"
                INSERT INTO favorite (media_item_id, created_at_ms)
                VALUES (?1, ?2)
                ON CONFLICT(media_item_id) DO UPDATE SET created_at_ms = favorite.created_at_ms
                "##,
                params![media_item_id, now],
            )
            .map_err(db_error)?;
    } else {
        connection
            .execute(
                "DELETE FROM favorite WHERE media_item_id = ?1",
                params![media_item_id],
            )
            .map_err(db_error)?;
    }
    get_media_item(connection, media_item_id)
}

pub fn set_user_rating(
    connection: &Connection,
    media_item_id: i64,
    rating: Option<f64>,
) -> Result<MediaItemDto, String> {
    let now = now_ms();
    if let Some(rating) = rating {
        let rating = rating.clamp(0.0, 10.0);
        connection
            .execute(
                r##"
                INSERT INTO user_rating (media_item_id, rating, created_at_ms, updated_at_ms)
                VALUES (?1, ?2, ?3, ?3)
                ON CONFLICT(media_item_id) DO UPDATE SET
                    rating = excluded.rating,
                    updated_at_ms = excluded.updated_at_ms
                "##,
                params![media_item_id, rating, now],
            )
            .map_err(db_error)?;
    } else {
        connection
            .execute(
                "DELETE FROM user_rating WHERE media_item_id = ?1",
                params![media_item_id],
            )
            .map_err(db_error)?;
    }
    get_media_item(connection, media_item_id)
}

pub fn set_watch_state(
    connection: &Connection,
    media_item_id: i64,
    media_file_path: Option<String>,
    state: String,
) -> Result<MediaItemDto, String> {
    let state = normalized_watch_state(&state)?;
    let now = now_ms();
    let media_file_id = if let Some(path) = media_file_path
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        let (file_id, file_item_id) = connection
            .query_row(
                "SELECT id, media_item_id FROM media_file WHERE path = ?1",
                params![path],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<i64>>(1)?)),
            )
            .optional()
            .map_err(db_error)?
            .ok_or_else(|| "Media file was not found.".to_string())?;
        if file_item_id != Some(media_item_id) {
            return Err("Media file does not belong to this media item.".to_string());
        }
        Some(file_id)
    } else {
        None
    };

    replace_watch_state(connection, media_item_id, media_file_id, state, now)?;
    get_media_item(connection, media_item_id)
}

pub fn list_file_watch_states_for_item(
    connection: &Connection,
    media_item_id: i64,
) -> Result<Vec<FileWatchStateDto>, String> {
    let mut statement = connection
        .prepare(
            r##"
            SELECT
                media_file.path,
                (
                    SELECT MAX(playback_history.played_at_ms)
                    FROM playback_history
                    WHERE playback_history.media_file_id = media_file.id
                ) AS last_played_at_ms,
                (
                    SELECT watch_state.state
                    FROM watch_state
                    WHERE watch_state.media_item_id = media_file.media_item_id
                        AND watch_state.media_file_id = media_file.id
                    ORDER BY watch_state.updated_at_ms DESC
                    LIMIT 1
                ) AS explicit_watch_state
            FROM media_file
            WHERE media_file.media_item_id = ?1
                AND media_file.scan_status = 'present'
            ORDER BY
                COALESCE(media_file.season, 0) ASC,
                COALESCE(media_file.episode_sort_key, media_file.episode * 1000, 0) ASC,
                media_file.title ASC
            "##,
        )
        .map_err(db_error)?;

    let rows = statement
        .query_map(params![media_item_id], |row| {
            let last_played_at_ms: Option<i64> = row.get(1)?;
            Ok(FileWatchStateDto {
                media_file_path: row.get(0)?,
                last_played_at_ms,
                watch_state: computed_watch_state(
                    row.get::<_, Option<String>>(2)?,
                    last_played_at_ms,
                ),
            })
        })
        .map_err(db_error)?;

    collect_rows(rows)
}

pub fn get_media_item(connection: &Connection, media_item_id: i64) -> Result<MediaItemDto, String> {
    list_media_items(connection)?
        .into_iter()
        .find(|item| item.id == media_item_id)
        .ok_or_else(|| "Media item was not found.".to_string())
}

fn replace_watch_state(
    connection: &Connection,
    media_item_id: i64,
    media_file_id: Option<i64>,
    state: &str,
    now: i64,
) -> Result<(), String> {
    match media_file_id {
        Some(file_id) => {
            connection
                .execute(
                    "DELETE FROM watch_state WHERE media_item_id = ?1 AND media_file_id = ?2",
                    params![media_item_id, file_id],
                )
                .map_err(db_error)?;
            connection
                .execute(
                    "INSERT INTO watch_state (media_item_id, media_file_id, state, updated_at_ms) VALUES (?1, ?2, ?3, ?4)",
                    params![media_item_id, file_id, state, now],
                )
                .map_err(db_error)?;
        }
        None => {
            connection
                .execute(
                    "DELETE FROM watch_state WHERE media_item_id = ?1 AND media_file_id IS NULL",
                    params![media_item_id],
                )
                .map_err(db_error)?;
            connection
                .execute(
                    "INSERT INTO watch_state (media_item_id, media_file_id, state, updated_at_ms) VALUES (?1, NULL, ?2, ?3)",
                    params![media_item_id, state, now],
                )
                .map_err(db_error)?;
        }
    }
    Ok(())
}

fn normalized_watch_state(value: &str) -> Result<&'static str, String> {
    match value.trim() {
        "unwatched" => Ok("unwatched"),
        "watching" => Ok("watching"),
        "watched" => Ok("watched"),
        _ => Err("Unknown watch state.".to_string()),
    }
}

fn computed_watch_state(explicit: Option<String>, last_played_at_ms: Option<i64>) -> String {
    explicit.unwrap_or_else(|| {
        if last_played_at_ms.is_some() {
            "watching".to_string()
        } else {
            "unwatched".to_string()
        }
    })
}
pub fn record_playback(
    connection: &Connection,
    video_path: &str,
    player_path: &str,
) -> Result<(), String> {
    let file_record = connection
        .query_row(
            "SELECT id, media_item_id FROM media_file WHERE path = ?1",
            params![video_path],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<i64>>(1)?)),
        )
        .optional()
        .map_err(db_error)?;

    let Some((media_file_id, media_item_id)) = file_record else {
        return Ok(());
    };

    let now = now_ms();
    connection
        .execute(
            r##"
            INSERT INTO playback_history (media_item_id, media_file_id, player_path, progress_ms, played_at_ms)
            VALUES (?1, ?2, ?3, NULL, ?4)
            "##,
            params![media_item_id, media_file_id, player_path, now],
        )
        .map_err(db_error)?;

    if let Some(media_item_id) = media_item_id {
        replace_watch_state(
            connection,
            media_item_id,
            Some(media_file_id),
            "watching",
            now,
        )?;
        replace_watch_state(connection, media_item_id, None, "watching", now)?;
    }

    Ok(())
}

fn upsert_media_source(connection: &Connection, root: &Path, now: i64) -> Result<i64, String> {
    let path = root.to_string_lossy().to_string();
    let name = root
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(&path)
        .to_string();

    connection
        .execute(
            r##"
            INSERT INTO media_source (path, name, created_at_ms, updated_at_ms)
            VALUES (?1, ?2, ?3, ?3)
            ON CONFLICT(path) DO UPDATE SET
                name = excluded.name,
                updated_at_ms = excluded.updated_at_ms
            "##,
            params![path, name, now],
        )
        .map_err(db_error)?;

    connection
        .query_row(
            "SELECT id FROM media_source WHERE path = ?1",
            params![path],
            |row| row.get(0),
        )
        .map_err(db_error)
}

fn insert_scan_job(connection: &Connection, source_id: i64, now: i64) -> Result<i64, String> {
    connection
        .execute(
            "INSERT INTO scan_job (source_id, status, started_at_ms) VALUES (?1, 'running', ?2)",
            params![source_id, now],
        )
        .map_err(db_error)?;

    Ok(connection.last_insert_rowid())
}

fn upsert_minimal_media_item(
    connection: &Connection,
    file: &MediaFile,
    now: i64,
) -> Result<i64, String> {
    let media_type = file.kind_guess.as_db_value();
    let identity_key = media_identity_key(file);
    let existing = connection
        .query_row(
            "SELECT id FROM media_item WHERE type = ?1 AND identity_key = ?2",
            params![media_type, identity_key],
            |row| row.get(0),
        )
        .optional()
        .map_err(db_error)?;

    if let Some(id) = existing {
        connection
            .execute(
                r##"
                UPDATE media_item
                SET
                    title = ?1,
                    year = COALESCE(year, ?2),
                    updated_at_ms = ?3
                WHERE id = ?4
                "##,
                params![
                    file.group_title,
                    file.year.map(|value| value as i64),
                    now,
                    id
                ],
            )
            .map_err(db_error)?;
        return Ok(id);
    }

    connection
        .execute(
            r##"
            INSERT INTO media_item (type, identity_key, title, year, created_at_ms, updated_at_ms)
            VALUES (?1, ?2, ?3, ?4, ?5, ?5)
            "##,
            params![
                media_type,
                identity_key,
                file.group_title,
                file.year.map(|value| value as i64),
                now
            ],
        )
        .map_err(db_error)?;

    Ok(connection.last_insert_rowid())
}

fn upsert_media_file(
    connection: &Connection,
    source_id: i64,
    media_item_id: i64,
    file: &MediaFile,
    now: i64,
) -> Result<i64, String> {
    connection
        .execute(
            r##"
            INSERT INTO media_file (
                source_id, media_item_id, path, relative_path, file_name, title, group_title,
                extension, size_bytes, duration_ms, modified_ms, quick_fingerprint, kind_guess, year,
                season, episode, episode_sort_key, episode_label, scan_status, first_seen_ms, last_seen_ms
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, 'present', ?19, ?19)
            ON CONFLICT(path) DO UPDATE SET
                source_id = excluded.source_id,
                media_item_id = excluded.media_item_id,
                relative_path = excluded.relative_path,
                file_name = excluded.file_name,
                title = excluded.title,
                group_title = excluded.group_title,
                extension = excluded.extension,
                size_bytes = excluded.size_bytes,
                duration_ms = COALESCE(excluded.duration_ms, media_file.duration_ms),
                modified_ms = excluded.modified_ms,
                quick_fingerprint = excluded.quick_fingerprint,
                kind_guess = excluded.kind_guess,
                year = excluded.year,
                season = excluded.season,
                episode = excluded.episode,
                episode_sort_key = excluded.episode_sort_key,
                episode_label = excluded.episode_label,
                scan_status = 'present',
                last_seen_ms = excluded.last_seen_ms
            "##,
            params![
                source_id,
                media_item_id,
                file.path,
                file.relative_path,
                file.file_name,
                file.title,
                file.group_title,
                file.extension,
                file.size_bytes as i64,
                file.duration_ms.map(|value| value as i64),
                file.modified_ms.map(|value| value as i64),
                file.quick_fingerprint,
                file.kind_guess.as_db_value(),
                file.year.map(|value| value as i64),
                file.season.map(|value| value as i64),
                file.episode.map(|value| value as i64),
                file.episode_sort_key.map(|value| value as i64),
                file.episode_label.as_deref(),
                now,
            ],
        )
        .map_err(db_error)?;

    connection
        .query_row(
            "SELECT id FROM media_file WHERE path = ?1",
            params![file.path],
            |row| row.get(0),
        )
        .map_err(db_error)
}

fn upsert_episode_if_needed(
    connection: &Connection,
    media_item_id: i64,
    media_file_id: i64,
    file: &MediaFile,
    now: i64,
) -> Result<(), String> {
    if file.season.is_none() && file.episode.is_none() {
        return Ok(());
    }

    connection
        .execute(
            r##"
            INSERT INTO episode (
                media_item_id, media_file_id, season_number, episode_number, episode_sort_key, episode_label, title, created_at_ms, updated_at_ms
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)
            ON CONFLICT(media_item_id, season_number, episode_sort_key) DO UPDATE SET
                media_file_id = excluded.media_file_id,
                episode_number = excluded.episode_number,
                episode_label = excluded.episode_label,
                title = excluded.title,
                updated_at_ms = excluded.updated_at_ms
            "##,
            params![
                media_item_id,
                media_file_id,
                file.season.map(|value| value as i64),
                file.episode.map(|value| value as i64),
                file.episode_sort_key
                    .or_else(|| file.episode.map(episode_sort_key_for_db))
                    .map(|value| value as i64),
                file.episode_label.as_deref(),
                file.title,
                now,
            ],
        )
        .map(|_| ())
        .map_err(db_error)
}

fn apply_local_discovery(
    connection: &Connection,
    media_item_id: i64,
    media_file_id: i64,
    discovery: &LocalDiscovery,
    now: i64,
) -> Result<(), String> {
    if discovery.metadata.title.is_some()
        || discovery.metadata.original_title.is_some()
        || discovery.metadata.year.is_some()
        || discovery.metadata.overview.is_some()
        || !discovery.metadata.genres.is_empty()
    {
        update_media_item_from_local_metadata(connection, media_item_id, discovery, now)?;
    }

    replace_local_artwork(connection, media_item_id, media_file_id, discovery, now)
}

fn update_media_item_from_local_metadata(
    connection: &Connection,
    media_item_id: i64,
    discovery: &LocalDiscovery,
    now: i64,
) -> Result<(), String> {
    let genres = if discovery.metadata.genres.is_empty() {
        None
    } else {
        Some(discovery.metadata.genres.join(","))
    };

    connection
        .execute(
            r##"
            UPDATE media_item
            SET
                title = CASE
                    WHEN ?1 IS NOT NULL AND NOT EXISTS (
                        SELECT 1 FROM user_override WHERE media_item_id = ?7 AND field = 'title'
                    ) THEN ?1
                    ELSE title
                END,
                original_title = COALESCE(original_title, ?2),
                year = COALESCE(year, ?3),
                overview = COALESCE(overview, ?4),
                genres = COALESCE(genres, ?5),
                updated_at_ms = ?6
            WHERE id = ?7
            "##,
            params![
                discovery.metadata.title.as_deref(),
                discovery.metadata.original_title.as_deref(),
                discovery.metadata.year.map(|value| value as i64),
                discovery.metadata.overview.as_deref(),
                genres,
                now,
                media_item_id,
            ],
        )
        .map(|_| ())
        .map_err(db_error)
}

fn replace_local_artwork(
    connection: &Connection,
    media_item_id: i64,
    media_file_id: i64,
    discovery: &LocalDiscovery,
    now: i64,
) -> Result<(), String> {
    connection
        .execute(
            "DELETE FROM artwork WHERE media_item_id = ?1 AND media_file_id = ?2 AND source = 'local'",
            params![media_item_id, media_file_id],
        )
        .map_err(db_error)?;

    let mut selected_poster = false;
    let mut selected_backdrop = false;

    for artwork in &discovery.artwork {
        let kind = artwork.kind.as_db_value();
        let selected = match kind {
            "poster" if !selected_poster => {
                selected_poster = true;
                1
            }
            "backdrop" | "fanart" if !selected_backdrop => {
                selected_backdrop = true;
                1
            }
            _ => 0,
        };

        connection
            .execute(
                r##"
                INSERT OR IGNORE INTO artwork (
                    media_item_id, media_file_id, kind, source, path, selected, created_at_ms
                )
                VALUES (?1, ?2, ?3, 'local', ?4, ?5, ?6)
                "##,
                params![
                    media_item_id,
                    media_file_id,
                    kind,
                    artwork.path,
                    selected,
                    now
                ],
            )
            .map_err(db_error)?;
    }

    Ok(())
}

fn normalized_filter(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty() && value != "all")
}

fn lowercase_contains(value: Option<&str>, query: &str) -> bool {
    value
        .map(|value| value.to_lowercase().contains(&query.to_lowercase()))
        .unwrap_or(false)
}

fn load_favorite_item_ids(
    connection: &Connection,
) -> Result<std::collections::HashSet<i64>, String> {
    let mut statement = connection
        .prepare("SELECT media_item_id FROM favorite")
        .map_err(db_error)?;
    let rows = statement
        .query_map([], |row| row.get::<_, i64>(0))
        .map_err(db_error)?;
    let mut ids = std::collections::HashSet::new();
    for row in rows {
        ids.insert(row.map_err(db_error)?);
    }
    Ok(ids)
}

fn load_recent_played(
    connection: &Connection,
) -> Result<std::collections::HashMap<i64, i64>, String> {
    let mut statement = connection
        .prepare(
            r##"
            SELECT media_item_id, MAX(played_at_ms)
            FROM playback_history
            WHERE media_item_id IS NOT NULL
            GROUP BY media_item_id
            "##,
        )
        .map_err(db_error)?;
    let rows = statement
        .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))
        .map_err(db_error)?;
    let mut played = std::collections::HashMap::new();
    for row in rows {
        let (media_item_id, played_at_ms) = row.map_err(db_error)?;
        played.insert(media_item_id, played_at_ms);
    }
    Ok(played)
}

fn load_file_search_item_ids(
    connection: &Connection,
    query: &str,
) -> Result<std::collections::HashSet<i64>, String> {
    let like = format!("%{}%", query.to_lowercase());
    let mut statement = connection
        .prepare(
            r##"
            SELECT DISTINCT media_item_id
            FROM media_file
            WHERE scan_status = 'present'
                AND media_item_id IS NOT NULL
                AND (
                    LOWER(file_name) LIKE ?1
                    OR LOWER(COALESCE(relative_path, '')) LIKE ?1
                    OR LOWER(title) LIKE ?1
                    OR LOWER(COALESCE(group_title, '')) LIKE ?1
                )
            "##,
        )
        .map_err(db_error)?;
    let rows = statement
        .query_map(params![like], |row| row.get::<_, i64>(0))
        .map_err(db_error)?;
    let mut ids = std::collections::HashSet::new();
    for row in rows {
        ids.insert(row.map_err(db_error)?);
    }
    Ok(ids)
}

fn parent_folder(value: &str) -> String {
    let normalized = value.replace('/', "\\");
    normalized
        .rsplit_once('\\')
        .map(|(folder, _)| folder.to_string())
        .unwrap_or_default()
}

fn normalize_path_for_compare(value: &str) -> String {
    value
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

fn parent_folder_matches(path: &str, normalized_folder: &str) -> bool {
    normalize_path_for_compare(&parent_folder(path)) == normalized_folder
}

fn cleanup_orphan_media_items(connection: &Connection) -> Result<(), String> {
    connection
        .execute(
            r##"
            DELETE FROM media_item
            WHERE NOT EXISTS (
                SELECT 1 FROM media_file WHERE media_file.media_item_id = media_item.id
            )
            AND NOT EXISTS (
                SELECT 1 FROM favorite WHERE favorite.media_item_id = media_item.id
            )
            AND NOT EXISTS (
                SELECT 1 FROM user_rating WHERE user_rating.media_item_id = media_item.id
            )
            AND NOT EXISTS (
                SELECT 1 FROM playback_history WHERE playback_history.media_item_id = media_item.id
            )
            AND NOT EXISTS (
                SELECT 1 FROM watch_state WHERE watch_state.media_item_id = media_item.id
            )
            AND NOT EXISTS (
                SELECT 1 FROM user_override WHERE user_override.media_item_id = media_item.id
            )
            "##,
            [],
        )
        .map(|_| ())
        .map_err(db_error)
}

fn media_identity_key(file: &MediaFile) -> String {
    match file.kind_guess {
        MediaKindGuess::Movie => {
            let title = normalize_identity(&file.group_title);
            let year = file
                .year
                .map(|value| value.to_string())
                .unwrap_or_else(|| "unknown".to_string());
            format!("movie:{title}:{year}")
        }
        MediaKindGuess::Series => {
            let title = normalize_identity(&series_identity_title(&file.group_title));
            let season = file.season.unwrap_or(1);
            format!("series:{title}:s{season:02}")
        }
        MediaKindGuess::Anime => {
            let title = normalize_identity(&series_identity_title(&file.group_title));
            let season = file.season.unwrap_or(1);
            format!("anime:{title}:s{season:02}")
        }
    }
}

fn series_identity_title(value: &str) -> String {
    let lower = value.to_ascii_lowercase();
    if let Some(index) = lower.find(" season ") {
        return value[..index].trim().to_string();
    }
    if let Some(index) = lower.find("season") {
        return value[..index].trim().to_string();
    }
    if let Some(index) = value.find('\u{7b2c}') {
        return value[..index].trim().to_string();
    }
    value.trim().to_string()
}

fn normalize_identity(value: &str) -> String {
    value
        .chars()
        .filter_map(|character| {
            if character.is_alphanumeric() || character.is_ascii() {
                Some(character.to_ascii_lowercase())
            } else if character.is_whitespace() {
                Some(' ')
            } else {
                Some(character)
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn collect_rows<T>(
    rows: rusqlite::MappedRows<'_, impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>>,
) -> Result<Vec<T>, String> {
    let mut values = Vec::new();
    for row in rows {
        values.push(row.map_err(db_error)?);
    }
    Ok(values)
}

fn attach_candidate_artwork_previews(
    connection: &Connection,
    items: &mut [MediaItemDto],
) -> Result<(), String> {
    for item in items {
        if item.poster_path.is_some() && item.backdrop_path.is_some() {
            continue;
        }
        let payload_json = connection
            .query_row(
                r##"
                SELECT payload_json
                FROM metadata_match
                WHERE media_item_id = ?1 AND status = 'candidate'
                ORDER BY confidence DESC, created_at_ms DESC, id DESC
                LIMIT 1
                "##,
                params![item.id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .map_err(db_error)?
            .flatten();
        let Some(payload_json) = payload_json else {
            continue;
        };
        let Ok(candidate) = serde_json::from_str::<MetadataCandidateDto>(&payload_json) else {
            continue;
        };
        if item.poster_path.is_none() {
            item.poster_path = candidate
                .cached_poster_path
                .clone()
                .or(candidate.poster_url.clone());
        }
        if item.backdrop_path.is_none() {
            item.backdrop_path = safe_candidate_backdrop_path(&candidate).map(ToOwned::to_owned);
        }
    }
    Ok(())
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or_default()
}

fn positive_u32(value: Option<i64>) -> Option<u32> {
    value.and_then(|value| (value > 0).then_some(value as u32))
}

fn episode_sort_key_for_db(episode: u32) -> u32 {
    episode.saturating_mul(1000)
}

fn db_error(error: rusqlite::Error) -> String {
    format!("Database error: {error}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{metadata::MetadataCandidateDto, scanner::MediaKindGuess};
    use std::{
        fs,
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };

    #[test]
    fn migration_creates_core_schema() {
        let connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");

        let version: i64 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .expect("read user_version");

        assert_eq!(version, 11);
        assert!(table_exists(&connection, "media_source"));
        assert!(table_exists(&connection, "media_file"));
        assert!(table_exists(&connection, "media_item"));
        assert!(table_exists(&connection, "metadata_match"));
        assert!(table_exists(&connection, "metadata_scan_state"));
        assert!(table_exists(&connection, "metadata_job"));
        assert!(table_exists(&connection, "watch_state"));
    }

    #[test]
    fn scan_results_are_persisted_and_upserted() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let files = vec![movie_file(
            r"D:\MediaLibrary\Movies\Example Movie (2024).mkv",
            "Movies\\Example Movie (2024).mkv",
            "Example Movie",
            Some(2024),
        )];

        save_scan_results(&mut connection, root, &files).expect("save scan");
        save_scan_results(&mut connection, root, &files).expect("save scan again");

        let source_count: i64 = connection
            .query_row("SELECT COUNT(*) FROM media_source", [], |row| row.get(0))
            .expect("source count");
        let file_count: i64 = connection
            .query_row("SELECT COUNT(*) FROM media_file", [], |row| row.get(0))
            .expect("file count");
        let job_count: i64 = connection
            .query_row("SELECT COUNT(*) FROM scan_job", [], |row| row.get(0))
            .expect("job count");

        assert_eq!(source_count, 1);
        assert_eq!(file_count, 1);
        assert_eq!(job_count, 2);
    }

    #[test]
    fn scan_results_mark_missing_files_and_create_episodes() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let episode_file = episode_file(
            r"D:\MediaLibrary\Series\Example Show\Season 01\Example Show S01E02.mkv",
            "Series\\Example Show\\Season 01\\Example Show S01E02.mkv",
            "Example Show",
            1,
            2,
        );

        save_scan_results(&mut connection, root, &[episode_file]).expect("save scan");
        save_scan_results(&mut connection, root, &[]).expect("save empty rescan");

        let present_count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM media_file WHERE scan_status = 'present'",
                [],
                |row| row.get(0),
            )
            .expect("present count");
        let missing_count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM media_file WHERE scan_status = 'missing'",
                [],
                |row| row.get(0),
            )
            .expect("missing count");
        let episode_count: i64 = connection
            .query_row("SELECT COUNT(*) FROM episode", [], |row| row.get(0))
            .expect("episode count");

        assert_eq!(present_count, 0);
        assert_eq!(missing_count, 1);
        assert_eq!(episode_count, 1);
    }

    #[test]
    fn scan_results_apply_local_metadata_and_artwork() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = unique_temp_dir("db-local-metadata");
        let movie_dir = root.join("Movies");
        fs::create_dir_all(&movie_dir).expect("create movie dir");
        fs::write(
            movie_dir.join("movie.nfo"),
            r##"<movie><title>Local NFO Title</title><year>2022</year><plot>Local overview.</plot><genre>Mystery</genre></movie>"##,
        )
        .expect("write nfo");
        fs::write(movie_dir.join("poster.jpg"), b"fake poster").expect("write poster");

        let file = movie_file(
            &movie_dir.join("movie.mkv").to_string_lossy(),
            "Movies\\movie.mkv",
            "movie",
            None,
        );

        save_scan_results(&mut connection, &root, &[file]).expect("save scan");

        let title: String = connection
            .query_row("SELECT title FROM media_item LIMIT 1", [], |row| row.get(0))
            .expect("read title");
        let artwork_count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM artwork WHERE source = 'local'",
                [],
                |row| row.get(0),
            )
            .expect("read artwork count");

        assert_eq!(title, "Local NFO Title");
        assert_eq!(artwork_count, 1);

        fs::remove_dir_all(&root).expect("cleanup temp dir");
    }

    #[test]
    fn filters_media_items_by_type_query_and_sort() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let movie = movie_file(
            r"D:\MediaLibrary\Movies\Example Movie.mkv",
            "Movies\\Example Movie.mkv",
            "Example Movie",
            Some(2024),
        );
        let series = episode_file(
            r"D:\MediaLibrary\Series\Example Show\S01E01.mkv",
            "Series\\Example Show\\S01E01.mkv",
            "Example Show",
            1,
            1,
        );

        save_scan_results(&mut connection, root, &[movie, series]).expect("save scan");
        connection
            .execute(
                "UPDATE media_item SET genres = 'Sci-Fi,Adventure', countries = 'China', rating = 8.5 WHERE title = 'Example Movie'",
                [],
            )
            .expect("update movie metadata");

        let movies = list_media_items_filtered(
            &connection,
            Some("Example Movie".to_string()),
            Some("movie".to_string()),
            Some("Sci-Fi".to_string()),
            Some("China".to_string()),
            Some(2024),
            Some("rating".to_string()),
            None,
            Some(true),
            Some(10),
        )
        .expect("filter media items");

        assert_eq!(movies.len(), 1);
        assert_eq!(movies[0].title, "Example Movie");
    }

    #[test]
    fn lists_media_folders_and_files_in_folder() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let file = movie_file(
            r"D:\MediaLibrary\Movies\Example Movie.mkv",
            "Movies\\Example Movie.mkv",
            "Example Movie",
            Some(2024),
        );

        save_scan_results(&mut connection, root, &[file]).expect("save scan");
        let folders = list_media_folders(&connection).expect("list folders");
        let movie_folder = folders
            .iter()
            .find(|folder| folder.relative_folder == "Movies")
            .expect("movie folder exists");
        let files = list_media_files_in_folder(&connection, movie_folder.folder_path.clone())
            .expect("list folder files");

        assert_eq!(movie_folder.file_count, 1);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].file_name, "Example Movie.mkv");
    }

    #[test]
    fn metadata_candidates_are_saved_sorted_and_context_uses_files() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let file = movie_file(
            r"D:\MediaLibrary\Movies\The Wandering Earth (2019).mkv",
            "Movies\\The Wandering Earth (2019).mkv",
            "The Wandering Earth",
            Some(2019),
        );
        save_scan_results(&mut connection, root, &[file]).expect("save scan");
        let item_id: i64 = connection
            .query_row("SELECT id FROM media_item LIMIT 1", [], |row| row.get(0))
            .expect("read item id");
        let context = get_metadata_search_context(&connection, item_id).expect("metadata context");
        assert_eq!(context.title, "The Wandering Earth");
        assert!(context.file_names.iter().any(|name| name.ends_with(".mkv")));

        let candidates = vec![
            metadata_candidate(item_id, "tmdb", "100", "The Wandering Earth", 0.96),
            metadata_candidate(item_id, "bangumi", "200", "Wandering Earth", 0.72),
        ];
        replace_metadata_candidates(&mut connection, item_id, &candidates)
            .expect("save candidates");
        let matches = list_metadata_matches(&connection, item_id).expect("list candidates");

        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0].external_id, "100");
        assert_eq!(matches[0].confidence, 0.96);

        let match_id = matches[0].id.expect("candidate id");
        ignore_metadata_match(&connection, match_id).expect("ignore candidate");
        let ignored = list_metadata_matches(&connection, item_id).expect("list ignored candidates");
        assert_eq!(
            ignored
                .iter()
                .find(|candidate| candidate.id == Some(match_id))
                .expect("ignored candidate")
                .status,
            "ignored"
        );
    }

    #[test]
    fn metadata_context_prioritizes_group_title_before_file_name() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let mut file = movie_file(
            r"D:\MediaLibrary\Movies\韩国\入殓师\Departures.m2ts",
            "Movies\\韩国\\入殓师\\Departures.m2ts",
            "Departures",
            None,
        );
        file.group_title = "入殓师".to_string();

        save_scan_results(&mut connection, root, &[file]).expect("save scan");
        let item_id: i64 = connection
            .query_row("SELECT id FROM media_item LIMIT 1", [], |row| row.get(0))
            .expect("read item id");
        let context = get_metadata_search_context(&connection, item_id).expect("metadata context");

        assert_eq!(context.title, "入殓师");
        assert_eq!(
            context.file_names.first().map(String::as_str),
            Some("入殓师")
        );
        assert!(context
            .file_names
            .iter()
            .any(|name| name == "Departures.m2ts"));
    }

    #[test]
    fn applies_metadata_candidate_and_writes_user_overrides() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let file = movie_file(
            r"D:\MediaLibrary\Movies\Unknown Movie.mkv",
            "Movies\\Unknown Movie.mkv",
            "Unknown Movie",
            None,
        );
        save_scan_results(&mut connection, root, &[file]).expect("save scan");
        let item_id: i64 = connection
            .query_row("SELECT id FROM media_item LIMIT 1", [], |row| row.get(0))
            .expect("read item id");
        let mut candidate = metadata_candidate(item_id, "tmdb", "100", "Matched Movie", 0.96);
        candidate.cached_poster_path = Some(r"D:\Artwork\poster.jpg".to_string());
        replace_metadata_candidates(&mut connection, item_id, &[candidate])
            .expect("save candidates");
        let match_id: i64 = connection
            .query_row("SELECT id FROM metadata_match LIMIT 1", [], |row| {
                row.get(0)
            })
            .expect("read match id");

        let item = apply_metadata_match(&mut connection, match_id).expect("apply candidate");
        let override_count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM user_override WHERE media_item_id = ?1",
                params![item_id],
                |row| row.get(0),
            )
            .expect("override count");
        let accepted_count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM metadata_match WHERE status = 'accepted'",
                [],
                |row| row.get(0),
            )
            .expect("accepted count");
        let selected_artwork: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM artwork WHERE media_item_id = ?1 AND selected = 1",
                params![item_id],
                |row| row.get(0),
            )
            .expect("artwork count");

        assert_eq!(item.title, "Matched Movie");
        assert_eq!(item.genres.as_deref(), Some("Sci-Fi"));
        assert_eq!(item.duration_ms, Some(7_500_000));
        assert!(override_count >= 4);
        assert_eq!(accepted_count, 1);
        assert_eq!(selected_artwork, 1);
        assert_eq!(item.poster_path.as_deref(), Some(r"D:\Artwork\poster.jpg"));
    }

    #[test]
    fn automatic_metadata_apply_does_not_select_remote_artwork() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let file = movie_file(
            r"D:\MediaLibrary\Movies\Unknown Movie.mkv",
            "Movies\\Unknown Movie.mkv",
            "Unknown Movie",
            None,
        );
        save_scan_results(&mut connection, root, &[file]).expect("save scan");
        let item_id: i64 = connection
            .query_row("SELECT id FROM media_item LIMIT 1", [], |row| row.get(0))
            .expect("read item id");
        let mut candidate = metadata_candidate(item_id, "tmdb", "100", "Matched Movie", 0.96);
        candidate.backdrop_url =
            Some("https://image.tmdb.org/t/p/original/backdrop.jpg".to_string());
        replace_metadata_candidates(&mut connection, item_id, &[candidate])
            .expect("save candidate");
        let match_id: i64 = connection
            .query_row("SELECT id FROM metadata_match LIMIT 1", [], |row| {
                row.get(0)
            })
            .expect("read match id");

        let item = apply_metadata_match_automatic(&mut connection, match_id)
            .expect("apply automatic candidate");

        assert_eq!(item.title, "Matched Movie");
        assert!(item.poster_path.is_none());
        assert!(item.backdrop_path.is_none());
    }

    #[test]
    fn automatic_metadata_apply_merges_duplicate_external_matches() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let files = vec![
            movie_file(
                r"D:\MediaLibrary\Movies\A Brighter Summer Day\BRIGHTER_SUMMER_DAY_A_D2\00235.m2ts",
                r"Movies\A Brighter Summer Day\BRIGHTER_SUMMER_DAY_A_D2\00235.m2ts",
                "BRIGHTER SUMMER DAY A D2",
                None,
            ),
            movie_file(
                r"D:\MediaLibrary\Movies\A Brighter Summer Day\A Brighter Summer Day.m2ts",
                r"Movies\A Brighter Summer Day\A Brighter Summer Day.m2ts",
                "A Brighter Summer Day",
                None,
            ),
        ];
        save_scan_results(&mut connection, root, &files).expect("save scan");
        let item_ids = connection
            .prepare("SELECT id FROM media_item ORDER BY id")
            .expect("prepare items")
            .query_map([], |row| row.get::<_, i64>(0))
            .expect("query items")
            .collect::<Result<Vec<_>, _>>()
            .expect("collect items");
        assert_eq!(item_ids.len(), 2);

        for item_id in &item_ids {
            replace_metadata_candidates(
                &mut connection,
                *item_id,
                &[metadata_candidate(
                    *item_id,
                    "tmdb",
                    "15804",
                    "A Brighter Summer Day",
                    0.96,
                )],
            )
            .expect("save candidate");
            let match_id: i64 = connection
                .query_row(
                    "SELECT id FROM metadata_match WHERE media_item_id = ?1 AND status = 'candidate' LIMIT 1",
                    params![item_id],
                    |row| row.get(0),
                )
                .expect("match id");
            apply_metadata_match_automatic(&mut connection, match_id).expect("apply automatic");
        }

        let item_count: i64 = connection
            .query_row("SELECT COUNT(*) FROM media_item", [], |row| row.get(0))
            .expect("item count");
        let file_count: i64 = connection
            .query_row("SELECT COUNT(*) FROM media_file", [], |row| row.get(0))
            .expect("file count");
        let distinct_file_items: i64 = connection
            .query_row(
                "SELECT COUNT(DISTINCT media_item_id) FROM media_file",
                [],
                |row| row.get(0),
            )
            .expect("distinct item count");

        assert_eq!(item_count, 1);
        assert_eq!(file_count, 2);
        assert_eq!(distinct_file_items, 1);
    }

    #[test]
    fn automatic_metadata_apply_selects_cached_backdrop() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let file = movie_file(
            r"D:\MediaLibrary\Movies\Unknown Movie.mkv",
            "Movies\\Unknown Movie.mkv",
            "Unknown Movie",
            None,
        );
        save_scan_results(&mut connection, root, &[file]).expect("save scan");
        let item_id: i64 = connection
            .query_row("SELECT id FROM media_item LIMIT 1", [], |row| row.get(0))
            .expect("read item id");
        let mut candidate = metadata_candidate(item_id, "tmdb", "100", "Matched Movie", 0.74);
        candidate.cached_backdrop_path = Some(r"D:\Artwork\backdrop.jpg".to_string());
        replace_metadata_candidates(&mut connection, item_id, &[candidate])
            .expect("save candidate");
        let match_id: i64 = connection
            .query_row("SELECT id FROM metadata_match LIMIT 1", [], |row| {
                row.get(0)
            })
            .expect("read match id");

        let item = apply_metadata_match_automatic(&mut connection, match_id)
            .expect("apply automatic candidate");

        assert_eq!(item.title, "Matched Movie");
        assert_eq!(
            item.backdrop_path.as_deref(),
            Some(r"D:\Artwork\backdrop.jpg")
        );
    }

    #[test]
    fn automatic_metadata_apply_replaces_previous_accepted_match() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let file = movie_file(
            r"D:\MediaLibrary\Movies\Unknown Movie.mkv",
            "Movies\\Unknown Movie.mkv",
            "Unknown Movie",
            None,
        );
        save_scan_results(&mut connection, root, &[file]).expect("save scan");
        let item_id: i64 = connection
            .query_row("SELECT id FROM media_item LIMIT 1", [], |row| row.get(0))
            .expect("read item id");
        replace_metadata_candidates(
            &mut connection,
            item_id,
            &[metadata_candidate(
                item_id,
                "tmdb",
                "old",
                "Wrong Match",
                0.51,
            )],
        )
        .expect("save old candidate");
        let old_match_id: i64 = connection
            .query_row("SELECT id FROM metadata_match LIMIT 1", [], |row| {
                row.get(0)
            })
            .expect("old match id");
        apply_metadata_match_automatic(&mut connection, old_match_id).expect("apply old match");

        replace_metadata_candidates(
            &mut connection,
            item_id,
            &[metadata_candidate(
                item_id,
                "tmdb",
                "new",
                "Correct Match",
                0.99,
            )],
        )
        .expect("save new candidate");
        let new_match_id: i64 = connection
            .query_row(
                "SELECT id FROM metadata_match WHERE external_id = 'new'",
                [],
                |row| row.get(0),
            )
            .expect("new match id");
        let item =
            apply_metadata_match_automatic(&mut connection, new_match_id).expect("apply new match");
        let accepted_count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM metadata_match WHERE media_item_id = ?1 AND status = 'accepted'",
                params![item_id],
                |row| row.get(0),
            )
            .expect("accepted count");
        let old_status: String = connection
            .query_row(
                "SELECT status FROM metadata_match WHERE id = ?1",
                params![old_match_id],
                |row| row.get(0),
            )
            .expect("old status");

        assert_eq!(item.title, "Correct Match");
        assert_eq!(accepted_count, 1);
        assert_eq!(old_status, "rejected");
    }

    #[test]
    fn low_confidence_accepted_match_is_requeued_for_repair() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let file = movie_file(
            r"D:\MediaLibrary\Movies\Unknown Movie.mkv",
            "Movies\\Unknown Movie.mkv",
            "Unknown Movie",
            None,
        );
        save_scan_results(&mut connection, root, &[file]).expect("save scan");
        let item_id: i64 = connection
            .query_row("SELECT id FROM media_item LIMIT 1", [], |row| row.get(0))
            .expect("read item id");
        let mut candidate = metadata_candidate(item_id, "tmdb", "weak", "Weak Match", 0.51);
        candidate.cached_poster_path = Some(r"D:\Artwork\poster.jpg".to_string());
        candidate.cached_backdrop_path = Some(r"D:\Artwork\backdrop.jpg".to_string());
        replace_metadata_candidates(&mut connection, item_id, &[candidate])
            .expect("save candidate");
        let match_id: i64 = connection
            .query_row("SELECT id FROM metadata_match LIMIT 1", [], |row| {
                row.get(0)
            })
            .expect("match id");
        apply_metadata_match_automatic(&mut connection, match_id).expect("apply weak match");
        record_metadata_scan_state(&connection, item_id, "applied", 1, None)
            .expect("record applied state");

        let contexts = list_auto_metadata_contexts(&connection, 20, 7 * 24 * 60 * 60 * 1000)
            .expect("auto metadata contexts");

        assert!(contexts
            .iter()
            .any(|context| context.media_item_id == item_id));
    }

    #[test]
    fn low_confidence_candidates_without_acceptance_wait_for_review() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let file = movie_file(
            r"D:\MediaLibrary\电影\英美\黑客帝国系列\黑客帝国1\The.Matrix.mkv",
            "电影\\英美\\黑客帝国系列\\黑客帝国1\\The.Matrix.mkv",
            "The Matrix",
            None,
        );
        save_scan_results(&mut connection, root, &[file]).expect("save scan");
        let item_id: i64 = connection
            .query_row("SELECT id FROM media_item LIMIT 1", [], |row| row.get(0))
            .expect("read item id");
        replace_metadata_candidates(
            &mut connection,
            item_id,
            &[metadata_candidate(
                item_id,
                "tmdb",
                "wrong",
                "英美剿匪战",
                0.80,
            )],
        )
        .expect("save weak candidate");
        record_metadata_scan_state(&connection, item_id, "candidates", 1, None)
            .expect("record candidate state");

        let contexts = list_auto_metadata_contexts(&connection, 20, 7 * 24 * 60 * 60 * 1000)
            .expect("auto metadata contexts");

        assert!(
            !contexts
                .iter()
                .any(|context| context.media_item_id == item_id),
            "low-confidence candidates should wait for review instead of being retried on every startup"
        );
    }

    #[test]
    fn accepted_same_title_with_better_local_hint_is_requeued_for_repair() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let file = movie_file(
            r"D:\MediaLibrary\Movies\Europe\奇迹-意大利\Le.meraviglie.mkv",
            "Movies\\Europe\\奇迹-意大利\\Le.meraviglie.mkv",
            "Le meraviglie",
            None,
        );
        save_scan_results(&mut connection, root, &[file]).expect("save scan");
        let item_id: i64 = connection
            .query_row("SELECT id FROM media_item LIMIT 1", [], |row| row.get(0))
            .expect("read item id");

        let mut wrong = metadata_candidate(item_id, "tmdb", "25074", "奇迹", 0.99);
        wrong.original_title = Some("奇蹟".to_string());
        wrong.year = Some(1989);
        wrong.countries = Some("Hong Kong".to_string());
        wrong.cached_poster_path = Some(r"D:\Artwork\wrong-poster.jpg".to_string());
        wrong.cached_backdrop_path = Some(r"D:\Artwork\wrong-backdrop.jpg".to_string());
        let mut correct = metadata_candidate(item_id, "tmdb", "265226", "奇迹", 0.99);
        correct.original_title = Some("Le meraviglie".to_string());
        correct.year = Some(2014);
        correct.countries = Some("Germany,Italy,Switzerland".to_string());
        replace_metadata_candidates(&mut connection, item_id, &[wrong, correct])
            .expect("save candidates");
        let wrong_id: i64 = connection
            .query_row(
                "SELECT id FROM metadata_match WHERE external_id = '25074'",
                [],
                |row| row.get(0),
            )
            .expect("wrong match id");
        apply_metadata_match_automatic(&mut connection, wrong_id).expect("apply wrong candidate");
        record_metadata_scan_state(&connection, item_id, "applied", 2, None)
            .expect("record applied state");

        let contexts = list_metadata_repair_contexts(&connection, 20).expect("repair contexts");

        assert!(
            contexts
                .iter()
                .any(|context| context.media_item_id == item_id),
            "same-title accepted match should be repaired when a rejected candidate has stronger local hints"
        );
    }

    #[test]
    fn best_candidate_preserves_scored_insert_order_when_confidence_ties() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let file = movie_file(
            r"D:\MediaLibrary\Movies\Europe\奇迹-意大利\Le.meraviglie.mkv",
            "Movies\\Europe\\奇迹-意大利\\Le.meraviglie.mkv",
            "Le meraviglie",
            None,
        );
        save_scan_results(&mut connection, root, &[file]).expect("save scan");
        let item_id: i64 = connection
            .query_row("SELECT id FROM media_item LIMIT 1", [], |row| row.get(0))
            .expect("read item id");

        let mut correct = metadata_candidate(item_id, "tmdb", "265226", "奇迹", 0.99);
        correct.year = Some(2014);
        let mut wrong = metadata_candidate(item_id, "tmdb", "25074", "奇迹", 0.99);
        wrong.year = Some(1989);
        replace_metadata_candidates(&mut connection, item_id, &[correct, wrong])
            .expect("save candidates");

        let best_id = best_metadata_candidate_id(&connection, item_id)
            .expect("best candidate")
            .expect("candidate id");
        let best_external_id: String = connection
            .query_row(
                "SELECT external_id FROM metadata_match WHERE id = ?1",
                params![best_id],
                |row| row.get(0),
            )
            .expect("best external id");

        assert_eq!(best_external_id, "265226");
    }

    #[test]
    fn best_candidate_uses_local_group_title_when_confidence_is_close() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let mut file = movie_file(
            r"D:\MediaLibrary\Movies\韩国\入殓师\Departures.m2ts",
            "Movies\\韩国\\入殓师\\Departures.m2ts",
            "Departures",
            None,
        );
        file.group_title = "入殓师".to_string();
        save_scan_results(&mut connection, root, &[file]).expect("save scan");
        let item_id: i64 = connection
            .query_row("SELECT id FROM media_item LIMIT 1", [], |row| row.get(0))
            .expect("read item id");

        let mut wrong = metadata_candidate(item_id, "tmdb", "1427653", "Departures", 0.99);
        wrong.year = Some(2026);
        wrong.countries = Some("United Kingdom".to_string());
        let mut correct = metadata_candidate(item_id, "tmdb", "16804", "入殓师", 0.96);
        correct.year = Some(2008);
        correct.countries = Some("Japan".to_string());
        replace_metadata_candidates(&mut connection, item_id, &[wrong.clone(), correct.clone()])
            .expect("save first candidates");
        let wrong_id: i64 = connection
            .query_row(
                "SELECT id FROM metadata_match WHERE external_id = '1427653'",
                [],
                |row| row.get(0),
            )
            .expect("wrong match id");
        apply_metadata_match_automatic(&mut connection, wrong_id).expect("apply wrong candidate");

        replace_metadata_candidates(&mut connection, item_id, &[wrong, correct])
            .expect("save repair candidates");
        let best_id = best_metadata_candidate_id(&connection, item_id)
            .expect("best candidate")
            .expect("candidate id");
        let best_external_id: String = connection
            .query_row(
                "SELECT external_id FROM metadata_match WHERE id = ?1",
                params![best_id],
                |row| row.get(0),
            )
            .expect("best external id");

        assert_eq!(best_external_id, "16804");
    }

    #[test]
    fn repair_existing_local_hint_matches_applies_better_stored_candidate() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let file = movie_file(
            r"D:\MediaLibrary\Movies\Korea\新世界\A New World.m2ts",
            "Movies\\Korea\\新世界\\A New World.m2ts",
            "A New World",
            None,
        );
        save_scan_results(&mut connection, root, &[file]).expect("save scan");
        let item_id: i64 = connection
            .query_row("SELECT id FROM media_item LIMIT 1", [], |row| row.get(0))
            .expect("read item id");

        let mut wrong = metadata_candidate(item_id, "tmdb", "11400", "新世界", 0.99);
        wrong.original_title = Some("The New World".to_string());
        wrong.year = Some(2005);
        wrong.countries = Some("United States of America,United Kingdom".to_string());
        let mut correct = metadata_candidate(item_id, "tmdb", "165213", "新世界", 0.99);
        correct.original_title = Some("신세계".to_string());
        correct.year = Some(2013);
        correct.countries = Some("South Korea".to_string());
        replace_metadata_candidates(&mut connection, item_id, &[wrong, correct])
            .expect("save candidates");
        let wrong_id: i64 = connection
            .query_row(
                "SELECT id FROM metadata_match WHERE external_id = '11400'",
                [],
                |row| row.get(0),
            )
            .expect("wrong match id");
        apply_metadata_match_automatic(&mut connection, wrong_id).expect("apply wrong candidate");

        let repaired =
            repair_existing_local_hint_matches(&mut connection).expect("repair existing hints");
        let accepted_external_id: String = connection
            .query_row(
                "SELECT external_id FROM metadata_match WHERE media_item_id = ?1 AND status = 'accepted'",
                params![item_id],
                |row| row.get(0),
            )
            .expect("accepted external id");

        assert_eq!(repaired, 1);
        assert_eq!(accepted_external_id, "165213");
    }

    #[test]
    fn accepted_match_missing_cached_artwork_is_requeued() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let file = movie_file(
            r"D:\MediaLibrary\Anime\Bocchi The Rock S01E01.mkv",
            "Anime\\Bocchi The Rock S01E01.mkv",
            "Bocchi The Rock",
            None,
        );
        save_scan_results(&mut connection, root, &[file]).expect("save scan");
        let item_id: i64 = connection
            .query_row("SELECT id FROM media_item LIMIT 1", [], |row| row.get(0))
            .expect("read item id");
        replace_metadata_candidates(
            &mut connection,
            item_id,
            &[metadata_candidate(
                item_id,
                "bangumi",
                "328609",
                "孤独摇滚！",
                0.99,
            )],
        )
        .expect("save candidate");
        let match_id: i64 = connection
            .query_row("SELECT id FROM metadata_match LIMIT 1", [], |row| {
                row.get(0)
            })
            .expect("read match id");
        apply_metadata_match_automatic(&mut connection, match_id).expect("apply candidate");
        connection
            .execute(
                "INSERT INTO metadata_job (media_item_id, job_kind, priority, status, attempt_count, next_run_at_ms, last_error, created_at_ms, updated_at_ms) VALUES (?1, 'search', 0, 'completed', 1, 0, NULL, 1, 1)",
                params![item_id],
            )
            .expect("insert completed metadata job");

        let queued = enqueue_missing_artwork_metadata_jobs(&connection, 20, 5)
            .expect("enqueue missing artwork");
        let queued_count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM metadata_job WHERE media_item_id = ?1 AND status = 'queued'",
                params![item_id],
                |row| row.get(0),
            )
            .expect("queued count");

        assert_eq!(queued, 1);
        assert_eq!(queued_count, 1);
    }

    #[test]
    fn accepted_bangumi_match_missing_only_backdrop_is_not_requeued() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let file = movie_file(
            r"D:\MediaLibrary\Anime\Bocchi The Rock S01E01.mkv",
            "Anime\\Bocchi The Rock S01E01.mkv",
            "Bocchi The Rock",
            None,
        );
        save_scan_results(&mut connection, root, &[file]).expect("save scan");
        let item_id: i64 = connection
            .query_row("SELECT id FROM media_item LIMIT 1", [], |row| row.get(0))
            .expect("read item id");
        let mut candidate =
            metadata_candidate(item_id, "bangumi", "328609", "Bocchi The Rock", 0.99);
        candidate.cached_poster_path = Some(r"D:\Artwork\bocchi-poster.jpg".to_string());
        candidate.backdrop_url = Some("https://lain.bgm.tv/pic/cover/l/test.jpg".to_string());
        replace_metadata_candidates(&mut connection, item_id, &[candidate])
            .expect("save candidate");
        let match_id: i64 = connection
            .query_row("SELECT id FROM metadata_match LIMIT 1", [], |row| {
                row.get(0)
            })
            .expect("read match id");
        apply_metadata_match_automatic(&mut connection, match_id).expect("apply candidate");
        record_metadata_scan_state(&connection, item_id, "applied", 1, None)
            .expect("record applied state");
        connection
            .execute(
                "INSERT INTO metadata_job (media_item_id, job_kind, priority, status, attempt_count, next_run_at_ms, last_error, created_at_ms, updated_at_ms) VALUES (?1, 'search', 0, 'completed', 1, 0, NULL, 1, 1)",
                params![item_id],
            )
            .expect("insert completed metadata job");

        let queued = enqueue_missing_artwork_metadata_jobs(&connection, 20, 5)
            .expect("enqueue missing artwork");
        let queued_count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM metadata_job WHERE media_item_id = ?1 AND status = 'queued'",
                params![item_id],
                |row| row.get(0),
            )
            .expect("queued count");

        assert_eq!(queued, 0);
        assert_eq!(queued_count, 0);
    }

    #[test]
    fn accepted_correct_tmdb_match_is_not_requeued_for_generic_folder_leaf() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let file = movie_file(
            r"D:\MediaLibrary\Movies\China\九品芝麻官.m2ts",
            "Movies\\China\\九品芝麻官.m2ts",
            "九品芝麻官",
            Some(1994),
        );
        save_scan_results(&mut connection, root, &[file]).expect("save scan");
        let item_id: i64 = connection
            .query_row("SELECT id FROM media_item LIMIT 1", [], |row| row.get(0))
            .expect("read item id");
        let mut accepted = metadata_candidate(item_id, "tmdb", "55156", "九品芝麻官", 0.99);
        accepted.original_title = Some("九品芝麻官".to_string());
        accepted.countries = Some("Hong Kong".to_string());
        accepted.cached_poster_path = Some(r"D:\Artwork\poster.jpg".to_string());
        accepted.cached_backdrop_path = Some(r"D:\Artwork\backdrop.jpg".to_string());
        let mut noisy = metadata_candidate(item_id, "tmdb", "757891", "中国人", 0.74);
        noisy.countries = Some("China".to_string());
        replace_metadata_candidates(&mut connection, item_id, &[accepted, noisy])
            .expect("save candidates");
        let accepted_id: i64 = connection
            .query_row(
                "SELECT id FROM metadata_match WHERE external_id = '55156'",
                [],
                |row| row.get(0),
            )
            .expect("accepted match id");
        apply_metadata_match_automatic(&mut connection, accepted_id).expect("apply accepted");
        record_metadata_scan_state(&connection, item_id, "applied", 2, None)
            .expect("record applied state");
        connection
            .execute(
                "INSERT INTO metadata_job (media_item_id, job_kind, priority, status, attempt_count, next_run_at_ms, last_error, created_at_ms, updated_at_ms) VALUES (?1, 'search', 0, 'completed', 1, 0, NULL, 1, 1)",
                params![item_id],
            )
            .expect("insert completed metadata job");

        let queued = enqueue_metadata_jobs(&connection, 20, 5, 7 * 24 * 60 * 60 * 1000)
            .expect("enqueue metadata jobs");

        assert_eq!(queued, 0);
    }

    #[test]
    fn list_media_items_uses_candidate_artwork_preview_before_acceptance() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let file = movie_file(
            r"D:\MediaLibrary\Movies\Preview.mkv",
            "Movies\\Preview.mkv",
            "Preview",
            None,
        );
        save_scan_results(&mut connection, root, &[file]).expect("save scan");
        let item_id: i64 = connection
            .query_row("SELECT id FROM media_item LIMIT 1", [], |row| row.get(0))
            .expect("read item id");
        let candidate = metadata_candidate(item_id, "tmdb", "100", "Preview", 0.96);
        replace_metadata_candidates(&mut connection, item_id, &[candidate])
            .expect("save candidate");

        let items = list_media_items(&connection).expect("list media");

        assert_eq!(
            items[0].poster_path.as_deref(),
            Some("https://image.tmdb.org/t/p/w500/poster.jpg")
        );
    }

    #[test]
    fn cached_candidate_artwork_is_not_selected_until_candidate_is_applied() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let file = movie_file(
            r"D:\MediaLibrary\Movies\Preview.mkv",
            "Movies\\Preview.mkv",
            "Preview",
            None,
        );
        save_scan_results(&mut connection, root, &[file]).expect("save scan");
        let item_id: i64 = connection
            .query_row("SELECT id FROM media_item LIMIT 1", [], |row| row.get(0))
            .expect("read item id");
        let candidate = metadata_candidate(item_id, "tmdb", "100", "Preview", 0.96);
        replace_metadata_candidates(&mut connection, item_id, &[candidate])
            .expect("save candidate");
        let match_id: i64 = connection
            .query_row("SELECT id FROM metadata_match LIMIT 1", [], |row| {
                row.get(0)
            })
            .expect("read match id");

        update_metadata_match_cached_artwork(
            &connection,
            match_id,
            "poster",
            r"D:\cache\poster.jpg",
        )
        .expect("cache candidate artwork");

        let selected_count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM artwork WHERE media_item_id = ?1 AND kind = 'poster' AND selected = 1",
                params![item_id],
                |row| row.get(0),
            )
            .expect("selected artwork count");
        assert_eq!(selected_count, 0);

        let candidate =
            get_metadata_candidate_by_id(&connection, match_id).expect("cached candidate");
        assert_eq!(
            candidate.cached_poster_path.as_deref(),
            Some(r"D:\cache\poster.jpg")
        );

        let applied = apply_metadata_match_automatic(&mut connection, match_id)
            .expect("apply cached candidate");
        assert_eq!(applied.poster_path.as_deref(), Some(r"D:\cache\poster.jpg"));
    }

    #[test]
    fn management_manual_edit_merge_split_and_ignore_work() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let first = movie_file(
            r"D:\MediaLibrary\Movies\First.mkv",
            "Movies\\First.mkv",
            "First",
            Some(2020),
        );
        let second = movie_file(
            r"D:\MediaLibrary\Movies\Second.mkv",
            "Movies\\Second.mkv",
            "Second",
            Some(2021),
        );
        save_scan_results(&mut connection, root, &[first.clone(), second.clone()])
            .expect("save scan");
        let first_id: i64 = connection
            .query_row(
                "SELECT id FROM media_item WHERE title = 'First'",
                [],
                |row| row.get(0),
            )
            .expect("first id");
        let second_id: i64 = connection
            .query_row(
                "SELECT id FROM media_item WHERE title = 'Second'",
                [],
                |row| row.get(0),
            )
            .expect("second id");

        let edited = update_media_item_manual(
            &mut connection,
            first_id,
            "anime".to_string(),
            "Edited First".to_string(),
            Some("Original First".to_string()),
            Some(2022),
            Some("Manual overview".to_string()),
            Some(8.8),
            Some("Japan".to_string()),
            Some("Animation".to_string()),
            Some(r"D:\poster.jpg".to_string()),
            None,
        )
        .expect("manual edit");
        assert_eq!(edited.media_type, "anime");
        assert_eq!(edited.poster_path.as_deref(), Some(r"D:\poster.jpg"));

        connection
            .execute(
                "INSERT INTO artwork (media_item_id, kind, source, path, selected, created_at_ms) VALUES (?1, 'poster', 'tmdb', ?2, 0, ?3)",
                params![first_id, r"D:\auto-poster.jpg", now_ms()],
            )
            .expect("insert automatic artwork");
        restore_automatic_artwork(&connection, first_id, "poster".to_string())
            .expect("restore automatic artwork");
        let selected_source: String = connection
            .query_row(
                "SELECT source FROM artwork WHERE media_item_id = ?1 AND kind = 'poster' AND selected = 1",
                params![first_id],
                |row| row.get(0),
            )
            .expect("selected artwork source");
        assert_eq!(selected_source, "tmdb");

        let split = split_media_file_to_new_item(
            &mut connection,
            r"D:\MediaLibrary\Movies\First.mkv".to_string(),
        )
        .expect("split file");
        assert_eq!(split.title, "First");

        let merged = merge_media_items(&mut connection, split.id, second_id).expect("merge items");
        assert_eq!(merged.id, second_id);

        ignore_media_file(
            &connection,
            r"D:\MediaLibrary\Movies\Second.mkv".to_string(),
        )
        .expect("ignore file");
        let ignored_status: String = connection
            .query_row(
                "SELECT scan_status FROM media_file WHERE path = ?1",
                params![r"D:\MediaLibrary\Movies\Second.mkv"],
                |row| row.get(0),
            )
            .expect("ignored status");
        assert_eq!(ignored_status, "ignored");
    }

    #[test]
    fn lists_artwork_assets_for_item() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let file = movie_file(
            r"D:\MediaLibrary\Movies\Artwork Movie.mkv",
            "Movies\\Artwork Movie.mkv",
            "Artwork Movie",
            Some(2024),
        );
        save_scan_results(&mut connection, root, &[file]).expect("save scan");
        let item_id: i64 = connection
            .query_row("SELECT id FROM media_item LIMIT 1", [], |row| row.get(0))
            .expect("read item id");
        let now = now_ms();
        connection
            .execute(
                "INSERT INTO artwork (media_item_id, kind, source, path, selected, created_at_ms) VALUES (?1, 'poster', 'local', ?2, 1, ?3)",
                params![item_id, r"D:\poster.jpg", now],
            )
            .expect("insert poster");
        connection
            .execute(
                "INSERT INTO artwork (media_item_id, kind, source, path, selected, created_at_ms) VALUES (?1, 'backdrop', 'local', ?2, 1, ?3)",
                params![item_id, r"D:\still.jpg", now + 1],
            )
            .expect("insert backdrop");
        insert_artwork_asset(
            &connection,
            item_id,
            "backdrop",
            "tmdb",
            r"D:\remote-extra.jpg",
            false,
        )
        .expect("insert extra backdrop");

        let assets =
            list_artwork_assets_for_item(&connection, item_id).expect("list artwork assets");
        assert!(assets.len() >= 3);
        assert_eq!(assets[0].role, "wide");
        assert!(assets.iter().any(|asset| asset.role == "poster"));
        assert!(assets
            .iter()
            .any(|asset| asset.path.ends_with("still.jpg") && asset.selected));
        assert!(assets
            .iter()
            .any(|asset| asset.path.ends_with("remote-extra.jpg") && !asset.selected));
    }

    #[test]
    fn series_identity_ignores_year_and_cleans_empty_auto_split_items() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let mut first = episode_file(
            r"D:\MediaLibrary\Shows\Example Show\S01E01.mkv",
            "Shows\\Example Show\\S01E01.mkv",
            "Example Show",
            1,
            1,
        );
        first.year = Some(2021);
        let mut second = episode_file(
            r"D:\MediaLibrary\Shows\Example Show\S01E02.mkv",
            "Shows\\Example Show\\S01E02.mkv",
            "Example Show",
            1,
            2,
        );
        second.year = Some(2022);

        connection
            .execute(
                "INSERT INTO media_item (type, identity_key, title, created_at_ms, updated_at_ms) VALUES ('series', 'series:example show:2021', 'Example Show', 1, 1)",
                [],
            )
            .expect("insert old split item");

        save_scan_results(&mut connection, root, &[first.clone(), second.clone()])
            .expect("save scan");

        let item_count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM media_item WHERE type = 'series'",
                [],
                |row| row.get(0),
            )
            .expect("count series items");
        let file_count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM media_file WHERE scan_status = 'present'",
                [],
                |row| row.get(0),
            )
            .expect("count present files");
        let identity_key: String = connection
            .query_row(
                "SELECT identity_key FROM media_item WHERE type = 'series'",
                [],
                |row| row.get(0),
            )
            .expect("read identity key");

        assert_eq!(item_count, 1);
        assert_eq!(file_count, 2);
        assert_eq!(identity_key, "series:example show:s01");
        assert_eq!(
            list_media_items(&connection)
                .expect("list media items")
                .len(),
            1
        );

        save_scan_results(&mut connection, root, &[first, second]).expect("save scan again");
        assert_eq!(
            list_media_items(&connection)
                .expect("list media items again")
                .len(),
            1
        );
    }

    #[test]
    fn season_identity_groups_same_season_and_splits_different_seasons() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let mut first = episode_file(
            r"D:\MediaLibrary\Shows\TheBoys第五季\EP01.mkv",
            "Shows\\TheBoys第五季\\EP01.mkv",
            "TheBoys Season 5",
            5,
            1,
        );
        first.kind_guess = MediaKindGuess::Series;
        let mut second = episode_file(
            r"D:\MediaLibrary\Shows\TheBoys第五季\EP02.mkv",
            "Shows\\TheBoys第五季\\EP02.mkv",
            "TheBoys Season 5",
            5,
            2,
        );
        second.kind_guess = MediaKindGuess::Series;
        let mut other_season = episode_file(
            r"D:\MediaLibrary\Shows\TheBoys第六季\EP01.mkv",
            "Shows\\TheBoys第六季\\EP01.mkv",
            "TheBoys Season 6",
            6,
            1,
        );
        other_season.kind_guess = MediaKindGuess::Series;

        save_scan_results(&mut connection, root, &[first, second, other_season])
            .expect("save scan");

        let item_count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM media_item WHERE type = 'series'",
                [],
                |row| row.get(0),
            )
            .expect("count series items");
        let season_five_files: i64 = connection
            .query_row(
                r##"
                SELECT COUNT(*)
                FROM media_file
                JOIN media_item ON media_item.id = media_file.media_item_id
                WHERE media_item.identity_key = 'series:theboys:s05'
                "##,
                [],
                |row| row.get(0),
            )
            .expect("count season five files");
        let season_six_files: i64 = connection
            .query_row(
                r##"
                SELECT COUNT(*)
                FROM media_file
                JOIN media_item ON media_item.id = media_file.media_item_id
                WHERE media_item.identity_key = 'series:theboys:s06'
                "##,
                [],
                |row| row.get(0),
            )
            .expect("count season six files");

        assert_eq!(item_count, 2);
        assert_eq!(season_five_files, 2);
        assert_eq!(season_six_files, 1);

        let season_five_id: i64 = connection
            .query_row(
                "SELECT id FROM media_item WHERE identity_key = 'series:theboys:s05'",
                [],
                |row| row.get(0),
            )
            .expect("season five id");
        let related =
            list_related_season_items(&connection, season_five_id).expect("list related seasons");
        let related_keys = related
            .iter()
            .filter_map(|item| item.identity_key.as_deref())
            .collect::<Vec<_>>();
        assert_eq!(
            related_keys,
            vec!["series:theboys:s05", "series:theboys:s06"]
        );
    }

    #[test]
    fn user_assets_drive_personal_sections_and_watch_state() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let movie = movie_file(
            r"D:\MediaLibrary\Movies\Personal Movie.mkv",
            "Movies\\Personal Movie.mkv",
            "Personal Movie",
            Some(2024),
        );
        save_scan_results(&mut connection, root, &[movie]).expect("save scan");
        let item_id: i64 = connection
            .query_row("SELECT id FROM media_item LIMIT 1", [], |row| row.get(0))
            .expect("read item id");

        let favorite = set_favorite(&connection, item_id, true).expect("set favorite");
        assert!(favorite.is_favorite);
        let rated = set_user_rating(&connection, item_id, Some(9.0)).expect("set rating");
        assert_eq!(rated.user_rating, Some(9.0));
        let watching = set_watch_state(&connection, item_id, None, "watching".to_string())
            .expect("set watch state");
        assert_eq!(watching.watch_state, "watching");

        let sections = list_personal_sections(&connection).expect("personal sections");
        assert_eq!(sections.continue_watching.len(), 1);
        assert_eq!(sections.favorites.len(), 1);
        assert_eq!(sections.high_rated.len(), 0);

        record_playback(
            &connection,
            r"D:\MediaLibrary\Movies\Personal Movie.mkv",
            r"C:\Player\player.exe",
        )
        .expect("record playback");
        let file_states =
            list_file_watch_states_for_item(&connection, item_id).expect("file states");
        assert_eq!(file_states.len(), 1);
        assert_eq!(file_states[0].watch_state, "watching");
        assert!(file_states[0].last_played_at_ms.is_some());
    }

    #[test]
    fn repairs_real_movie_paths_misclassified_by_weak_episode_rules() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = unique_temp_dir("db-repair-movie-context")
            .join("\u{5f71}\u{89c6}\u{4ec0}\u{4e48}\u{7684}\u{6700}\u{68d2}\u{4e86}");
        let heron_dir = root
            .join("\u{7535}\u{5f71}")
            .join("\u{5df2}\u{770b}")
            .join("\u{201c}\u{4f60}\u{60f3}\u{6d3b}\u{51fa}\u{600e}\u{6837}\u{7684}\u{4eba}\u{751f}\u{201c}");
        let rings_dir = root
            .join("\u{7535}\u{5f71}")
            .join("\u{82f1}\u{7f8e}")
            .join("\u{6307}\u{73af}\u{738b}\u{7cfb}\u{5217}")
            .join("\u{6307}\u{73af}\u{738b}1");
        fs::create_dir_all(&heron_dir).expect("create heron dir");
        fs::create_dir_all(&rings_dir).expect("create rings dir");
        let heron = heron_dir
            .join("The.Boy.and.the.Heron.2023.4K.HDR.DV.2160p.BDRemux.Ita.Eng.Jap.x265-NAHOM.mkv");
        let rings = rings_dir.join("The.Lord.of.the.Rings.2001.EXTENDED.PROPER.2160p.BluRay.REMUX.HEVC.DTS-HD.MA.TrueHD.7.1.Atmos-FGT.mkv");
        fs::write(&heron, vec![1_u8; 2048]).expect("write heron");
        fs::write(&rings, vec![1_u8; 2048]).expect("write rings");

        insert_bad_series_file(
            &connection,
            &root,
            &heron,
            "\u{4f60}\u{60f3}\u{6d3b}\u{51fa}\u{600e}\u{6837}\u{7684}\u{4eba}\u{751f} \u{7b2c}1\u{5b63}",
            265,
        );
        insert_bad_series_file(
            &connection,
            &root,
            &rings,
            "\u{6307}\u{73af}\u{738b}1 \u{7b2c}1\u{5b63}",
            2160,
        );

        let repaired = repair_movie_context_misclassified_files(&mut connection).expect("repair");
        assert_eq!(repaired, 2);

        let items = list_media_items(&connection).expect("list items");
        assert_eq!(items.len(), 2);
        assert!(items.iter().all(|item| item.media_type == "movie"));
        assert!(items.iter().all(|item| item.episode_count == 0));
        assert!(items.iter().any(|item| item.title
            == "\u{4f60}\u{60f3}\u{6d3b}\u{51fa}\u{600e}\u{6837}\u{7684}\u{4eba}\u{751f}"));
        assert!(items
            .iter()
            .any(|item| item.title == "\u{6307}\u{73af}\u{738b}1"));

        let bad_count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM media_file WHERE kind_guess <> 'movie' OR season IS NOT NULL OR episode IS NOT NULL",
                [],
                |row| row.get(0),
            )
            .expect("bad file count");
        assert_eq!(bad_count, 0);

        let temp_root = root.parent().expect("temp root").to_path_buf();
        fs::remove_dir_all(temp_root).expect("cleanup temp dir");
    }

    #[test]
    fn metadata_jobs_queue_take_and_finish_in_order() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let files = vec![
            movie_file(
                r"D:\MediaLibrary\Movie A (2024).mkv",
                "Movie A (2024).mkv",
                "Movie A",
                Some(2024),
            ),
            movie_file(
                r"D:\MediaLibrary\Movie B (2023).mkv",
                "Movie B (2023).mkv",
                "Movie B",
                Some(2023),
            ),
        ];
        save_scan_results(&mut connection, root, &files).expect("save scan");

        let queued = enqueue_metadata_jobs(&connection, 100, 5, 7 * 24 * 60 * 60 * 1000)
            .expect("enqueue jobs");
        assert_eq!(queued, 2);
        assert_eq!(
            metadata_job_counts(&mut connection).expect("counts"),
            (2, 0, 0, 0)
        );

        let job = take_next_metadata_job(&mut connection)
            .expect("take job")
            .expect("queued job");
        assert!(job.media_item_id > 0);
        assert_eq!(job.attempt_count, 0);
        assert_eq!(
            metadata_job_counts(&mut connection).expect("counts"),
            (1, 1, 0, 0)
        );

        let reset = reset_running_metadata_jobs(&connection).expect("reset running jobs");
        assert_eq!(reset, 1);
        assert_eq!(
            metadata_job_counts(&mut connection).expect("counts"),
            (2, 0, 0, 0)
        );
        let job = take_next_metadata_job(&mut connection)
            .expect("take reset job")
            .expect("reset queued job");

        finish_metadata_job(&connection, job.id, "completed", None).expect("finish job");
        assert_eq!(
            metadata_job_counts(&mut connection).expect("counts"),
            (1, 0, 1, 0)
        );
        assert_eq!(
            metadata_job_progress_counts(&mut connection).expect("progress counts"),
            (1, 0, 1, 0, 0)
        );

        let deferred_job = take_next_metadata_job(&mut connection)
            .expect("take deferred job")
            .expect("remaining queued job");
        defer_metadata_job(
            &connection,
            deferred_job.id,
            10 * 60 * 1000,
            Some("metadata_timeout"),
        )
        .expect("defer job");
        assert_eq!(
            metadata_job_progress_counts(&mut connection).expect("deferred progress counts"),
            (0, 0, 1, 0, 1)
        );
    }

    #[test]
    fn deferred_metadata_scan_state_counts_as_retry_failure() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let files = vec![movie_file(
            r"D:\MediaLibrary\Movie A (2024).mkv",
            "Movie A (2024).mkv",
            "Movie A",
            Some(2024),
        )];
        save_scan_results(&mut connection, root, &files).expect("save scan");
        let item_id: i64 = connection
            .query_row("SELECT id FROM media_item LIMIT 1", [], |row| row.get(0))
            .expect("media item id");

        record_metadata_scan_state(
            &connection,
            item_id,
            "deferred",
            0,
            Some("metadata_timeout"),
        )
        .expect("record deferred");
        record_metadata_scan_state(
            &connection,
            item_id,
            "deferred",
            0,
            Some("metadata_timeout"),
        )
        .expect("record second deferred");

        let failure_count: i64 = connection
            .query_row(
                "SELECT failure_count FROM metadata_scan_state WHERE media_item_id = ?1",
                params![item_id],
                |row| row.get(0),
            )
            .expect("failure count");
        assert_eq!(failure_count, 2);

        record_metadata_scan_state(&connection, item_id, "applied", 1, None)
            .expect("record applied");
        let reset_count: i64 = connection
            .query_row(
                "SELECT failure_count FROM metadata_scan_state WHERE media_item_id = ?1",
                params![item_id],
                |row| row.get(0),
            )
            .expect("reset count");
        assert_eq!(reset_count, 0);
    }

    #[test]
    fn completed_empty_incomplete_metadata_jobs_are_requeued() {
        let mut connection = Connection::open_in_memory().expect("open in-memory database");
        run_migrations(&connection).expect("run migrations");
        let root = Path::new(r"D:\MediaLibrary");
        let file = episode_file(
            r"D:\MediaLibrary\Series\Chernobyl\Chernobyl.S01E01.mkv",
            "Series\\Chernobyl\\Chernobyl.S01E01.mkv",
            "Chernobyl Season 1",
            1,
            1,
        );
        save_scan_results(&mut connection, root, &[file]).expect("save scan");
        let item_id: i64 = connection
            .query_row("SELECT id FROM media_item LIMIT 1", [], |row| row.get(0))
            .expect("media item id");
        record_metadata_scan_state(
            &connection,
            item_id,
            "empty",
            0,
            Some("No metadata candidates found."),
        )
        .expect("record empty");
        connection
            .execute(
                "INSERT INTO metadata_job (media_item_id, job_kind, priority, status, attempt_count, next_run_at_ms, last_error, created_at_ms, updated_at_ms) VALUES (?1, 'search', 0, 'completed', 1, 0, NULL, 1, 1)",
                params![item_id],
            )
            .expect("insert completed job");

        let queued = enqueue_metadata_jobs(&connection, 20, 5, 7 * 24 * 60 * 60 * 1000)
            .expect("enqueue incomplete completed job");

        assert_eq!(queued, 1);
        let status: String = connection
            .query_row(
                "SELECT status FROM metadata_job WHERE media_item_id = ?1",
                params![item_id],
                |row| row.get(0),
            )
            .expect("job status");
        assert_eq!(status, "queued");
    }

    fn movie_file(path: &str, relative_path: &str, title: &str, year: Option<u32>) -> MediaFile {
        MediaFile {
            path: path.to_string(),
            relative_path: relative_path.to_string(),
            file_name: Path::new(path)
                .file_name()
                .and_then(|value| value.to_str())
                .unwrap_or("movie.mkv")
                .to_string(),
            title: title.to_string(),
            group_title: title.to_string(),
            extension: "mkv".to_string(),
            size_bytes: 1024,
            duration_ms: Some(7_200_000),
            modified_ms: Some(100),
            quick_fingerprint: format!("fingerprint-{path}"),
            kind_guess: MediaKindGuess::Movie,
            year,
            season: None,
            episode: None,
            episode_sort_key: None,
            episode_label: None,
            poster_path: None,
            backdrop_path: None,
        }
    }

    fn insert_bad_series_file(
        connection: &Connection,
        root: &Path,
        path: &Path,
        title: &str,
        episode: i64,
    ) {
        let now = 1000_i64 + episode;
        connection
            .execute(
                "INSERT OR IGNORE INTO media_source (path, name, created_at_ms, updated_at_ms) VALUES (?1, 'source', ?2, ?2)",
                params![root.to_string_lossy().to_string(), now],
            )
            .expect("insert source");
        let source_id: i64 = connection
            .query_row(
                "SELECT id FROM media_source WHERE path = ?1",
                params![root.to_string_lossy().to_string()],
                |row| row.get(0),
            )
            .expect("source id");
        connection
            .execute(
                "INSERT INTO media_item (type, identity_key, title, created_at_ms, updated_at_ms) VALUES ('series', ?1, ?2, ?3, ?3)",
                params![format!("series:{episode}"), title, now],
            )
            .expect("insert item");
        let item_id = connection.last_insert_rowid();
        let relative_path = path
            .strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .to_string();
        let file_name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("movie.mkv")
            .to_string();
        connection
            .execute(
                r##"
                INSERT INTO media_file (
                    source_id, media_item_id, path, relative_path, file_name, title, group_title,
                    extension, size_bytes, modified_ms, quick_fingerprint, kind_guess, year,
                    season, episode, episode_sort_key, episode_label, scan_status, first_seen_ms, last_seen_ms
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, 'mkv', 2048, ?7, ?8, 'series', NULL, 1, ?9, ?10, NULL, 'present', ?7, ?7)
                "##,
                params![
                    source_id,
                    item_id,
                    path.to_string_lossy().to_string(),
                    relative_path,
                    file_name,
                    title,
                    now,
                    format!("bad-{episode}"),
                    episode,
                    episode * 1000,
                ],
            )
            .expect("insert file");
        let file_id = connection.last_insert_rowid();
        connection
            .execute(
                "INSERT INTO episode (media_item_id, media_file_id, season_number, episode_number, episode_sort_key, title, created_at_ms, updated_at_ms) VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6, ?6)",
                params![item_id, file_id, episode, episode * 1000, title, now],
            )
            .expect("insert episode");
    }

    fn episode_file(
        path: &str,
        relative_path: &str,
        title: &str,
        season: u32,
        episode: u32,
    ) -> MediaFile {
        MediaFile {
            path: path.to_string(),
            relative_path: relative_path.to_string(),
            file_name: Path::new(path)
                .file_name()
                .and_then(|value| value.to_str())
                .unwrap_or("episode.mkv")
                .to_string(),
            title: title.to_string(),
            group_title: title.to_string(),
            extension: "mkv".to_string(),
            size_bytes: 2048,
            duration_ms: Some(2_640_000),
            modified_ms: Some(200),
            quick_fingerprint: format!("fingerprint-{path}"),
            kind_guess: MediaKindGuess::Series,
            year: None,
            season: Some(season),
            episode: Some(episode),
            episode_sort_key: Some(episode_sort_key_for_db(episode)),
            episode_label: None,
            poster_path: None,
            backdrop_path: None,
        }
    }

    fn metadata_candidate(
        media_item_id: i64,
        provider: &str,
        external_id: &str,
        title: &str,
        confidence: f64,
    ) -> MetadataCandidateDto {
        MetadataCandidateDto {
            id: None,
            media_item_id,
            provider: provider.to_string(),
            external_id: external_id.to_string(),
            media_type: "movie".to_string(),
            title: title.to_string(),
            original_title: None,
            year: Some(2019),
            overview: Some("Overview".to_string()),
            rating: Some(7.8),
            countries: Some("China".to_string()),
            genres: Some("Sci-Fi".to_string()),
            duration_ms: Some(7_500_000),
            poster_url: Some("https://image.tmdb.org/t/p/w500/poster.jpg".to_string()),
            backdrop_url: None,
            cached_poster_path: None,
            cached_backdrop_path: None,
            extra_backdrop_urls: Vec::new(),
            confidence,
            status: "candidate".to_string(),
            failure_reason: None,
        }
    }

    fn table_exists(connection: &Connection, table_name: &str) -> bool {
        connection
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
                params![table_name],
                |_| Ok(()),
            )
            .optional()
            .expect("query sqlite_master")
            .is_some()
    }

    fn unique_temp_dir(label: &str) -> PathBuf {
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time")
            .as_nanos();
        std::env::temp_dir().join(format!("local-cinema-{label}-{suffix}"))
    }
}
