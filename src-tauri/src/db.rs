use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::achievements::Achievements;
use crate::config;
use crate::folders::Folder;
use crate::minecraft::{CatalogEntry, InstalledVersion};
use crate::model::{Art, ArtUrls, Game, Platform, Source, Tier};
use crate::prefs::Prefs;

const SCHEMA_VERSION: i64 = 8;

/// Tabla de juegos con una columna por campo: sin blob JSON, se puede
/// filtrar, ordenar e indexar directamente desde SQL.
const GAMES_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS games (
    id TEXT PRIMARY KEY NOT NULL,
    title TEXT NOT NULL COLLATE NOCASE,
    source TEXT NOT NULL,
    app_id INTEGER,
    executable TEXT,
    manual_exe INTEGER NOT NULL DEFAULT 0 CHECK (manual_exe IN (0, 1)),
    install_dir TEXT NOT NULL,
    platform TEXT NOT NULL,
    platform_locked INTEGER NOT NULL DEFAULT 0 CHECK (platform_locked IN (0, 1)),
    blocked INTEGER NOT NULL DEFAULT 0 CHECK (blocked IN (0, 1)),
    prefix TEXT,
    proton TEXT,
    size_bytes INTEGER,
    playtime_min INTEGER NOT NULL DEFAULT 0,
    last_played INTEGER,
    last_session_min INTEGER NOT NULL DEFAULT 0,
    favorite INTEGER NOT NULL DEFAULT 0 CHECK (favorite IN (0, 1)),
    favorite_updated_at INTEGER NOT NULL DEFAULT 0,
    art_hero TEXT,
    art_cover TEXT,
    art_logo TEXT,
    art_icon TEXT,
    art_background TEXT,
    sgdb_id INTEGER,
    rawg_id INTEGER,
    art_rev INTEGER NOT NULL DEFAULT 0,
    banner_background INTEGER NOT NULL DEFAULT 0 CHECK (banner_background IN (0, 1)),
    tier TEXT NOT NULL DEFAULT 'unknown',
    bg_x REAL NOT NULL DEFAULT 0,
    bg_y REAL NOT NULL DEFAULT 0,
    bg_zoom REAL NOT NULL DEFAULT 1,
    accent TEXT,
    art_hero_url TEXT,
    art_cover_url TEXT,
    art_logo_url TEXT,
    art_icon_url TEXT,
    art_background_url TEXT,
    sync_updated_at INTEGER NOT NULL DEFAULT 0,
    custom_title INTEGER NOT NULL DEFAULT 0 CHECK (custom_title IN (0, 1)),
    emulator TEXT,
    console TEXT
);

CREATE INDEX IF NOT EXISTS idx_games_source ON games(source);
CREATE INDEX IF NOT EXISTS idx_games_platform ON games(platform);
CREATE INDEX IF NOT EXISTS idx_games_favorite ON games(favorite);
CREATE INDEX IF NOT EXISTS idx_games_title ON games(title COLLATE NOCASE);
CREATE INDEX IF NOT EXISTS idx_games_recent ON games(last_played DESC);
"#;

const GAME_COLUMNS: &str = "id, title, source, app_id, executable, manual_exe, install_dir, \
    platform, platform_locked, blocked, prefix, proton, size_bytes, playtime_min, \
    last_played, last_session_min, favorite, favorite_updated_at, art_hero, art_cover, \
    art_logo, art_icon, art_background, sgdb_id, rawg_id, art_rev, banner_background, \
    tier, bg_x, bg_y, bg_zoom, accent, art_hero_url, art_cover_url, art_logo_url, \
    art_icon_url, art_background_url, sync_updated_at, custom_title, emulator, console";

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS folders (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL COLLATE NOCASE,
    updated_at INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS folder_games (
    folder_id TEXT NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
    game_id TEXT NOT NULL,
    position INTEGER NOT NULL,
    PRIMARY KEY (folder_id, game_id)
);

CREATE INDEX IF NOT EXISTS idx_folder_games_game ON folder_games(game_id);

CREATE TABLE IF NOT EXISTS prefs (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    sort TEXT NOT NULL DEFAULT 'recent',
    source TEXT,
    platform TEXT,
    favorites_only INTEGER NOT NULL DEFAULT 0 CHECK (favorites_only IN (0, 1)),
    library_order TEXT NOT NULL DEFAULT '[]',
    rail_order TEXT NOT NULL DEFAULT '[]',
    updated_at INTEGER NOT NULL DEFAULT 0
);

INSERT OR IGNORE INTO prefs (id) VALUES (1);

CREATE TABLE IF NOT EXISTS achievement_sets (
    app_id INTEGER PRIMARY KEY NOT NULL,
    payload TEXT NOT NULL,
    updated_at INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS minecraft_versions (
    id TEXT PRIMARY KEY NOT NULL,
    position INTEGER NOT NULL,
    payload TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS minecraft_catalog (
    kind TEXT NOT NULL,
    game_version TEXT NOT NULL DEFAULT '',
    payload TEXT NOT NULL,
    updated_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (kind, game_version)
);
"#;

/// Consulta de biblioteca que llega desde la interfaz.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GameQuery {
    pub text: String,
    pub source: Option<String>,
    pub platform: Option<String>,
    pub favorites_only: bool,
    pub sort: String,
    pub folder_id: Option<String>,
    pub library_order: Vec<String>,
    #[serde(skip)]
    pub include_minecraft: bool,
    #[serde(skip)]
    pub include_dolphin: bool,
    #[serde(skip)]
    pub include_pcsx2: bool,
}

impl Default for GameQuery {
    fn default() -> Self {
        Self {
            text: String::new(),
            source: None,
            platform: None,
            favorites_only: false,
            sort: "recent".to_string(),
            folder_id: None,
            library_order: Vec::new(),
            include_minecraft: false,
            include_dolphin: false,
            include_pcsx2: false,
        }
    }
}

/// Acceso compartido a `auera.db`. La conexión vive detrás de un mutex para
/// serializar escrituras y consultas de la biblioteca, las carpetas y las
/// preferencias.
#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
    /// Ruta del archivo local; `None` para bases de datos en memoria.
    path: Option<PathBuf>,
}

impl Database {
    pub fn open() -> Result<Self, String> {
        Self::open_at(&config::data_dir().join("auera.db"))
    }

    pub fn open_at(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let conn = Connection::open(path).map_err(|error| error.to_string())?;
        configure(&conn)?;
        init_schema(&conn)?;
        let dir = path.parent().unwrap_or_else(|| Path::new("."));
        migrate_legacy(&conn, dir)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            path: Some(path.to_path_buf()),
        })
    }

    pub fn open_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|error| error.to_string())?;
        configure(&conn)?;
        init_schema(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            path: None,
        })
    }

    fn lock(&self) -> Result<MutexGuard<'_, Connection>, String> {
        self.conn
            .lock()
            .map_err(|_| "La base de datos quedó bloqueada".to_string())
    }

    /// Elimina la base de datos local y crea una vacía en su lugar.
    ///
    /// En Windows no se puede borrar un archivo abierto, así que la conexión
    /// actual se sustituye por una en memoria antes de eliminar `auera.db`
    /// (y sus archivos WAL/SHM) y se vuelve a abrir al final.
    pub fn reset(&self) -> Result<(), String> {
        let mut guard = self.lock()?;
        let placeholder = Connection::open_in_memory().map_err(|error| error.to_string())?;
        let previous = std::mem::replace(&mut *guard, placeholder);
        drop(previous);

        if let Some(path) = &self.path {
            // Primero los auxiliares y el archivo principal al final: si algo
            // falla, la base original sigue intacta y se puede reabrir.
            for suffix in ["-wal", "-shm", ""] {
                let target = sidecar(path, suffix);
                match std::fs::remove_file(&target) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => {
                        let conn =
                            Connection::open(path).map_err(|error| error.to_string())?;
                        configure(&conn)?;
                        *guard = conn;
                        return Err(format!(
                            "No se pudo eliminar {}: {error}",
                            target.display()
                        ));
                    }
                }
            }
        }

        let conn = match &self.path {
            Some(path) => Connection::open(path).map_err(|error| error.to_string())?,
            None => Connection::open_in_memory().map_err(|error| error.to_string())?,
        };
        configure(&conn)?;
        init_schema(&conn)?;
        // Evita que un `library.json` antiguo se reimporte en el siguiente arranque.
        mark_legacy_imported(&conn)?;
        *guard = conn;
        Ok(())
    }

    pub fn load_games(&self) -> Result<Vec<Game>, String> {
        let conn = self.lock()?;
        let sql = format!("SELECT {GAME_COLUMNS} FROM games");
        let mut stmt = conn.prepare(&sql).map_err(|error| error.to_string())?;
        let rows = stmt
            .query_map([], game_from_row)
            .map_err(|error| error.to_string())?;
        let mut games = Vec::new();
        for row in rows {
            games.push(row.map_err(|error| error.to_string())?);
        }
        games.sort_by_key(|game| game.title.to_lowercase());
        Ok(games)
    }

    /// Guarda la biblioteca completa. Las altas y modificaciones se hacen con
    /// `upsert`; solo se eliminan los ids que ya no existen en memoria.
    pub fn sync_games(&self, games: &[Game]) -> Result<(), String> {
        let conn = self.lock()?;
        let tx = conn
            .unchecked_transaction()
            .map_err(|error| error.to_string())?;
        let existing: Vec<String> = {
            let mut stmt = tx
                .prepare("SELECT id FROM games")
                .map_err(|error| error.to_string())?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|error| error.to_string())?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|error| error.to_string())?
        };
        let keep: HashSet<&str> = games.iter().map(|game| game.id.as_str()).collect();
        for id in existing {
            if !keep.contains(id.as_str()) {
                tx.execute("DELETE FROM games WHERE id = ?1", [&id])
                    .map_err(|error| error.to_string())?;
            }
        }
        for game in games {
            upsert_game(&tx, game).map_err(|error| error.to_string())?;
        }
        tx.commit().map_err(|error| error.to_string())
    }

    pub fn query_games(&self, query: &GameQuery) -> Result<Vec<Game>, String> {
        let conn = self.lock()?;
        let sql = format!(
            r#"
                SELECT {GAME_COLUMNS} FROM games
                WHERE (?1 = '' OR title LIKE '%' || ?1 || '%')
                  AND (
                    ?2 IS NULL
                    OR (?2 = 'folders' AND source IN ('manual', 'desktop'))
                    OR source = ?2
                  )
                  AND (?3 IS NULL OR platform = ?3)
                  AND (?4 = 0 OR favorite = 1)
                  AND (
                    ?5 IS NULL
                    OR EXISTS (
                        SELECT 1 FROM folder_games fg
                        WHERE fg.folder_id = ?5 AND fg.game_id = games.id
                    )
                  )
                  AND (?6 = 1 OR source <> 'minecraft')
                  AND (?8 = 1 OR COALESCE(emulator, '') <> 'dolphin')
                  AND (?9 = 1 OR COALESCE(emulator, '') <> 'pcsx2')
                ORDER BY
                  CASE WHEN ?7 = 'name' THEN title END COLLATE NOCASE ASC,
                  CASE WHEN ?7 = 'recent' THEN COALESCE(last_played, 0) END DESC,
                  CASE WHEN ?7 = 'playtime' THEN playtime_min END DESC,
                  CASE WHEN ?7 = 'size' THEN COALESCE(size_bytes, 0) END DESC,
                  title COLLATE NOCASE ASC
                "#
        );
        let mut stmt = conn.prepare(&sql).map_err(|error| error.to_string())?;
        let text = query.text.trim();
        let source = query.source.as_deref();
        let platform = query.platform.as_deref();
        let folder = query.folder_id.as_deref();
        let rows = stmt
            .query_map(
                params![
                    text,
                    source,
                    platform,
                    query.favorites_only as i64,
                    folder,
                    query.include_minecraft as i64,
                    query.sort.as_str(),
                    query.include_dolphin as i64,
                    query.include_pcsx2 as i64,
                ],
                game_from_row,
            )
            .map_err(|error| error.to_string())?;
        let mut games = Vec::new();
        for row in rows {
            games.push(row.map_err(|error| error.to_string())?);
        }
        if query.sort == "manual" && !query.library_order.is_empty() {
            let positions: std::collections::HashMap<&str, usize> = query
                .library_order
                .iter()
                .enumerate()
                .map(|(index, id)| (id.as_str(), index))
                .collect();
            games.sort_by_key(|game| {
                positions
                    .get(game.id.as_str())
                    .copied()
                    .unwrap_or(usize::MAX)
            });
        }
        Ok(games)
    }

    pub fn load_folders(&self) -> Result<Vec<Folder>, String> {
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare("SELECT id, name, updated_at FROM folders ORDER BY name COLLATE NOCASE")
            .map_err(|error| error.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })
            .map_err(|error| error.to_string())?;
        let mut folders = Vec::new();
        for row in rows {
            let (id, name, sync_updated_at) = row.map_err(|error| error.to_string())?;
            let games = folder_games(&conn, &id)?;
            folders.push(Folder {
                id,
                name,
                games,
                sync_updated_at,
            });
        }
        Ok(folders)
    }

    pub fn sync_folders(&self, folders: &[Folder]) -> Result<(), String> {
        let conn = self.lock()?;
        let tx = conn
            .unchecked_transaction()
            .map_err(|error| error.to_string())?;
        tx.execute("DELETE FROM folder_games", [])
            .map_err(|error| error.to_string())?;
        tx.execute("DELETE FROM folders", [])
            .map_err(|error| error.to_string())?;
        for folder in folders {
            tx.execute(
                "INSERT INTO folders (id, name, updated_at) VALUES (?1, ?2, ?3)",
                params![folder.id, folder.name, folder.sync_updated_at],
            )
            .map_err(|error| error.to_string())?;
            for (position, game_id) in folder.games.iter().enumerate() {
                tx.execute(
                    "INSERT INTO folder_games (folder_id, game_id, position)
                     VALUES (?1, ?2, ?3)",
                    params![folder.id, game_id, position as i64],
                )
                .map_err(|error| error.to_string())?;
            }
        }
        tx.commit().map_err(|error| error.to_string())
    }

    pub fn load_prefs(&self) -> Result<Prefs, String> {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT sort, source, platform, favorites_only, library_order, rail_order, updated_at
                 FROM prefs WHERE id = 1",
                [],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, i64>(6)?,
                    ))
                },
            )
            .optional()
            .map_err(|error| error.to_string())?;
        let Some((sort, source, platform, favorites_only, library_order, rail_order, sync_updated_at)) = row else {
            return Ok(Prefs::default());
        };
        Ok(Prefs {
            sort: decode_key(&sort).unwrap_or_default(),
            source: source.and_then(|value| decode_key(&value)),
            platform: platform.and_then(|value| decode_key(&value)),
            favorites_only: favorites_only != 0,
            library_order: parse_list(&library_order),
            rail_order: parse_list(&rail_order),
            sync_updated_at,
        })
    }

    pub fn save_prefs(&self, prefs: &Prefs) -> Result<(), String> {
        let conn = self.lock()?;
        save_prefs_on(&conn, prefs).map_err(|error| error.to_string())
    }

    pub fn load_deleted_games(&self) -> Result<HashMap<String, i64>, String> {
        let conn = self.lock()?;
        let raw = conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'deleted_games'",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        match raw {
            Some(raw) => serde_json::from_str(&raw)
                .map_err(|error| format!("Borrados locales no válidos: {error}")),
            None => Ok(HashMap::new()),
        }
    }

    pub fn save_deleted_games(&self, deleted: &HashMap<String, i64>) -> Result<(), String> {
        let raw = serde_json::to_string(deleted).map_err(|error| error.to_string())?;
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO meta (key, value) VALUES ('deleted_games', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![raw],
        )
        .map_err(|error| error.to_string())?;
        Ok(())
    }

    pub fn load_achievements(&self, app_id: u32) -> Result<Option<Achievements>, String> {
        let conn = self.lock()?;
        let raw = conn
            .query_row(
                "SELECT payload FROM achievement_sets WHERE app_id = ?1",
                [app_id as i64],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        raw.map(|payload| {
            serde_json::from_str::<Achievements>(&payload).map_err(|error| error.to_string())
        })
        .transpose()
    }

    pub fn save_achievements(&self, achievements: &Achievements) -> Result<(), String> {
        let payload = serde_json::to_string(achievements).map_err(|error| error.to_string())?;
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO achievement_sets (app_id, payload, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(app_id) DO UPDATE SET
                payload = excluded.payload,
                updated_at = excluded.updated_at",
            params![achievements.app_id as i64, payload, crate::model::unix_now()],
        )
        .map_err(|error| error.to_string())?;
        Ok(())
    }

    pub fn load_minecraft_versions(&self) -> Result<Vec<InstalledVersion>, String> {
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare("SELECT payload FROM minecraft_versions ORDER BY position")
            .map_err(|error| error.to_string())?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|error| error.to_string())?;
        let mut versions = Vec::new();
        for row in rows {
            let payload = row.map_err(|error| error.to_string())?;
            let version = serde_json::from_str::<InstalledVersion>(&payload)
                .map_err(|error| error.to_string())?;
            versions.push(version);
        }
        Ok(versions)
    }

    pub fn save_minecraft_versions(&self, versions: &[InstalledVersion]) -> Result<(), String> {
        let conn = self.lock()?;
        let tx = conn
            .unchecked_transaction()
            .map_err(|error| error.to_string())?;
        tx.execute("DELETE FROM minecraft_versions", [])
            .map_err(|error| error.to_string())?;
        for (position, version) in versions.iter().enumerate() {
            let payload = serde_json::to_string(version).map_err(|error| error.to_string())?;
            tx.execute(
                "INSERT INTO minecraft_versions (id, position, payload)
                 VALUES (?1, ?2, ?3)",
                params![version.id, position as i64, payload],
            )
            .map_err(|error| error.to_string())?;
        }
        tx.commit().map_err(|error| error.to_string())
    }

    pub fn load_minecraft_catalog(
        &self,
        kind: &str,
        game_version: &str,
    ) -> Result<Option<Vec<CatalogEntry>>, String> {
        let conn = self.lock()?;
        let raw = conn
            .query_row(
                "SELECT payload FROM minecraft_catalog
                 WHERE kind = ?1 AND game_version = ?2",
                params![kind, game_version],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        raw.map(|payload| {
            serde_json::from_str::<Vec<CatalogEntry>>(&payload).map_err(|error| error.to_string())
        })
        .transpose()
    }

    pub fn save_minecraft_catalog(
        &self,
        kind: &str,
        game_version: &str,
        entries: &[CatalogEntry],
    ) -> Result<(), String> {
        let payload = serde_json::to_string(entries).map_err(|error| error.to_string())?;
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO minecraft_catalog (kind, game_version, payload, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(kind, game_version) DO UPDATE SET
                payload = excluded.payload,
                updated_at = excluded.updated_at",
            params![
                kind,
                game_version,
                payload,
                crate::model::unix_now()
            ],
        )
        .map_err(|error| error.to_string())?;
        Ok(())
    }
}

fn configure(conn: &Connection) -> Result<(), String> {
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(|error| error.to_string())?;
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;")
        .map_err(|error| error.to_string())
}

fn init_schema(conn: &Connection) -> Result<(), String> {
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|error| error.to_string())?;
    if version > SCHEMA_VERSION {
        return Err(format!(
            "La base de datos usa el esquema {version}, más reciente que el soportado ({SCHEMA_VERSION})"
        ));
    }
    conn.execute_batch(SCHEMA)
        .map_err(|error| error.to_string())?;
    conn.execute_batch(GAMES_SCHEMA)
        .map_err(|error| error.to_string())?;
    migrate_schema(conn)?;
    if version != SCHEMA_VERSION {
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn ensure_column(
    conn: &Connection,
    table: &str,
    column: &str,
    declaration: &str,
) -> Result<(), String> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .map_err(|error| error.to_string())?;
    let exists = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|error| error.to_string())?
        .filter_map(Result::ok)
        .any(|name| name == column);
    if !exists {
        conn.execute(
            &format!("ALTER TABLE {table} ADD COLUMN {column} {declaration}"),
            [],
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn migrate_schema(conn: &Connection) -> Result<(), String> {
    for table in ["folders", "prefs"] {
        ensure_column(conn, table, "updated_at", "INTEGER NOT NULL DEFAULT 0")?;
    }
    migrate_games_table(conn)?;
    for column in [
        "art_hero_url",
        "art_cover_url",
        "art_logo_url",
        "art_icon_url",
        "art_background_url",
    ] {
        ensure_column(conn, "games", column, "TEXT")?;
    }
    ensure_column(
        conn,
        "games",
        "sync_updated_at",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    ensure_column(
        conn,
        "games",
        "custom_title",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    ensure_column(conn, "games", "emulator", "TEXT")?;
    ensure_column(conn, "games", "console", "TEXT")?;
    Ok(())
}

/// Reconstruye la tabla `games` del esquema antiguo (columna `payload` con el
/// juego en JSON) al esquema de columnas. Conserva todos los juegos.
fn migrate_games_table(conn: &Connection) -> Result<(), String> {
    let columns: Vec<String> = {
        let mut stmt = conn
            .prepare("PRAGMA table_info(games)")
            .map_err(|error| error.to_string())?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(|error| error.to_string())?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| error.to_string())?
    };
    if !columns.iter().any(|name| name == "payload") {
        return Ok(());
    }

    let legacy = {
        let mut stmt = conn
            .prepare("SELECT payload FROM games")
            .map_err(|error| error.to_string())?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|error| error.to_string())?;
        let mut games = Vec::new();
        for row in rows {
            let raw = row.map_err(|error| error.to_string())?;
            match serde_json::from_str::<Game>(&raw) {
                Ok(game) => games.push(game),
                Err(error) => eprintln!(
                    "No se pudo migrar un juego del formato antiguo: {error}"
                ),
            }
        }
        games
    };

    let tx = conn
        .unchecked_transaction()
        .map_err(|error| error.to_string())?;
    tx.execute_batch("DROP TABLE games;").map_err(|error| error.to_string())?;
    tx.execute_batch(GAMES_SCHEMA).map_err(|error| error.to_string())?;
    for game in &legacy {
        upsert_game(&tx, game).map_err(|error| error.to_string())?;
    }
    tx.commit().map_err(|error| error.to_string())
}

fn migrate_legacy(conn: &Connection, dir: &Path) -> Result<(), String> {
    let imported = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'legacy_import'",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    if imported.is_some() {
        return Ok(());
    }

    let library_path = dir.join("library.json");
    let folders_path = dir.join("folders.json");
    let prefs_path = dir.join("prefs.json");
    let mut backups = Vec::new();

    let tx = conn
        .unchecked_transaction()
        .map_err(|error| error.to_string())?;
    match read_json::<Vec<Game>>(&library_path) {
        Ok(Some(games)) => {
            for game in &games {
                upsert_game(&tx, game).map_err(|error| error.to_string())?;
            }
            backups.push(library_path);
        }
        Ok(None) => {}
        Err(error) => eprintln!("No se pudo importar library.json: {error}"),
    }
    match read_json::<FoldersFile>(&folders_path) {
        Ok(Some(file)) => {
            for folder in &file.folders {
                tx.execute(
                    "INSERT OR REPLACE INTO folders (id, name) VALUES (?1, ?2)",
                    params![folder.id, folder.name],
                )
                .map_err(|error| error.to_string())?;
                for (position, game_id) in folder.games.iter().enumerate() {
                    tx.execute(
                        "INSERT OR REPLACE INTO folder_games (folder_id, game_id, position)
                         VALUES (?1, ?2, ?3)",
                        params![folder.id, game_id, position as i64],
                    )
                    .map_err(|error| error.to_string())?;
                }
            }
            backups.push(folders_path);
        }
        Ok(None) => {}
        Err(error) => eprintln!("No se pudo importar folders.json: {error}"),
    }
    match read_json::<Prefs>(&prefs_path) {
        Ok(Some(prefs)) => {
            save_prefs_on(&tx, &prefs).map_err(|error| error.to_string())?;
            backups.push(prefs_path);
        }
        Ok(None) => {}
        Err(error) => eprintln!("No se pudo importar prefs.json: {error}"),
    }
    tx.execute(
        "INSERT INTO meta (key, value) VALUES ('legacy_import', 'done')
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [],
    )
    .map_err(|error| error.to_string())?;
    tx.commit().map_err(|error| error.to_string())?;

    for path in backups {
        let backup = backup_path(&path);
        if let Err(error) = std::fs::rename(&path, &backup) {
            eprintln!(
                "La importación terminó, pero no se pudo respaldar {}: {error}",
                path.display()
            );
        }
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
struct FoldersFile {
    #[serde(default)]
    folders: Vec<Folder>,
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    if !path.is_file() {
        return Ok(None);
    }
    let raw =
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    serde_json::from_str(&raw)
        .map(Some)
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn backup_path(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_default();
    name.push(".bak");
    path.with_file_name(name)
}

/// Ruta de un archivo auxiliar de SQLite (`-wal`, `-shm`, ...).
fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

fn mark_legacy_imported(conn: &Connection) -> Result<(), String> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES ('legacy_import', 'done')
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

fn folder_games(conn: &Connection, folder_id: &str) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare("SELECT game_id FROM folder_games WHERE folder_id = ?1 ORDER BY position")
        .map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map([folder_id], |row| row.get::<_, String>(0))
        .map_err(|error| error.to_string())?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| error.to_string())
}

fn path_text(path: &Option<PathBuf>) -> Option<String> {
    path.as_ref().map(|p| p.to_string_lossy().into_owned())
}

fn game_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Game> {
    let path = |index: usize| -> rusqlite::Result<Option<PathBuf>> {
        Ok(row.get::<_, Option<String>>(index)?.map(PathBuf::from))
    };
    let source_raw: String = row.get(2)?;
    let platform_raw: String = row.get(7)?;
    let tier_raw: String = row.get(27)?;
    let emulator_raw: Option<String> = row.get(39)?;
    Ok(Game {
        id: row.get(0)?,
        title: row.get(1)?,
        source: decode_key(&source_raw).unwrap_or(Source::Manual),
        emulator: emulator_raw.as_deref().and_then(decode_key),
        console: row.get(40)?,
        app_id: row.get::<_, Option<i64>>(3)?.map(|value| value.max(0) as u32),
        executable: path(4)?,
        manual_exe: row.get::<_, i64>(5)? != 0,
        install_dir: PathBuf::from(row.get::<_, String>(6)?),
        platform: decode_key(&platform_raw).unwrap_or_else(Platform::current),
        platform_locked: row.get::<_, i64>(8)? != 0,
        blocked: row.get::<_, i64>(9)? != 0,
        prefix: path(10)?,
        proton: row.get(11)?,
        size_bytes: row.get::<_, Option<i64>>(12)?.map(|value| value.max(0) as u64),
        playtime_min: row.get::<_, i64>(13)?.max(0) as u64,
        last_played: row.get(14)?,
        last_session_min: row.get::<_, i64>(15)?.max(0) as u64,
        favorite: row.get::<_, i64>(16)? != 0,
        favorite_updated_at: row.get(17)?,
        art: Art {
            hero: path(18)?,
            cover: path(19)?,
            logo: path(20)?,
            icon: path(21)?,
            background: path(22)?,
            urls: ArtUrls {
                hero: row.get(32)?,
                cover: row.get(33)?,
                logo: row.get(34)?,
                icon: row.get(35)?,
                background: row.get(36)?,
            },
        },
        sgdb_id: row.get::<_, Option<i64>>(23)?.map(|value| value.max(0) as u32),
        rawg_id: row.get::<_, Option<i64>>(24)?.map(|value| value.max(0) as u32),
        art_rev: row.get::<_, i64>(25)?.max(0) as u64,
        banner_background: row.get::<_, i64>(26)? != 0,
        tier: decode_key(&tier_raw).unwrap_or(Tier::Unknown),
        accent: row.get(31)?,
        bg_x: row.get::<_, f64>(28)? as f32,
        bg_y: row.get::<_, f64>(29)? as f32,
        bg_zoom: row.get::<_, f64>(30)? as f32,
        sync_updated_at: row.get(37)?,
        custom_title: row.get::<_, i64>(38)? != 0,
    })
}

fn upsert_game(conn: &Connection, game: &Game) -> rusqlite::Result<()> {
    let source = encode_key(&game.source);
    let platform = encode_key(&game.platform);
    let tier = encode_key(&game.tier);
    let emulator = game.emulator.as_ref().map(encode_key);
    let install_dir = game.install_dir.to_string_lossy().into_owned();
    let executable = path_text(&game.executable);
    let prefix = path_text(&game.prefix);
    let art_hero = path_text(&game.art.hero);
    let art_cover = path_text(&game.art.cover);
    let art_logo = path_text(&game.art.logo);
    let art_icon = path_text(&game.art.icon);
    let art_background = path_text(&game.art.background);
    let art_hero_url = game.art.urls.hero.as_deref();
    let art_cover_url = game.art.urls.cover.as_deref();
    let art_logo_url = game.art.urls.logo.as_deref();
    let art_icon_url = game.art.urls.icon.as_deref();
    let art_background_url = game.art.urls.background.as_deref();
    let playtime = game.playtime_min.min(i64::MAX as u64) as i64;
    let last_session = game.last_session_min.min(i64::MAX as u64) as i64;
    let art_rev = game.art_rev.min(i64::MAX as u64) as i64;
    let size = game
        .size_bytes
        .map(|value| value.min(i64::MAX as u64) as i64);
    conn.execute(
        "INSERT INTO games
            (id, title, source, app_id, executable, manual_exe, install_dir,
             platform, platform_locked, blocked, prefix, proton, size_bytes,
             playtime_min, last_played, last_session_min, favorite,
             favorite_updated_at, art_hero, art_cover, art_logo, art_icon,
             art_background, sgdb_id, rawg_id, art_rev, banner_background, tier,
             bg_x, bg_y, bg_zoom, accent, art_hero_url, art_cover_url,
             art_logo_url, art_icon_url, art_background_url, sync_updated_at, custom_title,
             emulator, console)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                 ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26,
                 ?27, ?28, ?29, ?30, ?31, ?32, ?33, ?34, ?35, ?36, ?37, ?38, ?39,
                 ?40, ?41)
         ON CONFLICT(id) DO UPDATE SET
            title = excluded.title,
            source = excluded.source,
            app_id = excluded.app_id,
            executable = excluded.executable,
            manual_exe = excluded.manual_exe,
            install_dir = excluded.install_dir,
            platform = excluded.platform,
            platform_locked = excluded.platform_locked,
            blocked = excluded.blocked,
            prefix = excluded.prefix,
            proton = excluded.proton,
            size_bytes = excluded.size_bytes,
            playtime_min = excluded.playtime_min,
            last_played = excluded.last_played,
            last_session_min = excluded.last_session_min,
            favorite = excluded.favorite,
            favorite_updated_at = excluded.favorite_updated_at,
            art_hero = excluded.art_hero,
            art_cover = excluded.art_cover,
            art_logo = excluded.art_logo,
            art_icon = excluded.art_icon,
            art_background = excluded.art_background,
            sgdb_id = excluded.sgdb_id,
            rawg_id = excluded.rawg_id,
            art_rev = excluded.art_rev,
            banner_background = excluded.banner_background,
            tier = excluded.tier,
            bg_x = excluded.bg_x,
            bg_y = excluded.bg_y,
            bg_zoom = excluded.bg_zoom,
            accent = excluded.accent,
            art_hero_url = excluded.art_hero_url,
            art_cover_url = excluded.art_cover_url,
            art_logo_url = excluded.art_logo_url,
            art_icon_url = excluded.art_icon_url,
            art_background_url = excluded.art_background_url,
            sync_updated_at = excluded.sync_updated_at,
            custom_title = excluded.custom_title,
            emulator = excluded.emulator,
            console = excluded.console",
        params![
            game.id,
            game.title,
            source,
            game.app_id.map(|value| value as i64),
            executable,
            game.manual_exe as i64,
            install_dir,
            platform,
            game.platform_locked as i64,
            game.blocked as i64,
            prefix,
            game.proton,
            size,
            playtime,
            game.last_played,
            last_session,
            game.favorite as i64,
            game.favorite_updated_at,
            art_hero,
            art_cover,
            art_logo,
            art_icon,
            art_background,
            game.sgdb_id.map(|value| value as i64),
            game.rawg_id.map(|value| value as i64),
            art_rev,
            game.banner_background as i64,
            tier,
            game.bg_x as f64,
            game.bg_y as f64,
            game.bg_zoom as f64,
            game.accent,
            art_hero_url,
            art_cover_url,
            art_logo_url,
            art_icon_url,
            art_background_url,
            game.sync_updated_at,
            game.custom_title as i64,
            emulator,
            game.console,
        ],
    )?;
    Ok(())
}

fn save_prefs_on(conn: &Connection, prefs: &Prefs) -> rusqlite::Result<()> {
    let sort = encode_key(&prefs.sort);
    let source = prefs.source.map(|source| encode_key(&source));
    let platform = prefs.platform.map(|platform| encode_key(&platform));
    let library_order = serde_json::to_string(&prefs.library_order)
        .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
    let rail_order = serde_json::to_string(&prefs.rail_order)
        .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
    conn.execute(
        "INSERT INTO prefs
            (id, sort, source, platform, favorites_only, library_order, rail_order, updated_at)
         VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(id) DO UPDATE SET
            sort = excluded.sort,
            source = excluded.source,
            platform = excluded.platform,
            favorites_only = excluded.favorites_only,
            library_order = excluded.library_order,
            rail_order = excluded.rail_order,
            updated_at = excluded.updated_at",
        params![
            sort,
            source,
            platform,
            prefs.favorites_only as i64,
            library_order,
            rail_order,
            prefs.sync_updated_at,
        ],
    )?;
    Ok(())
}

fn encode_key<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn decode_key<T: DeserializeOwned>(raw: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(raw.to_string())).ok()
}

fn parse_list(raw: &str) -> Vec<String> {
    serde_json::from_str(raw).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::achievements::{Achievement, Achievements};
    use crate::folders::Folder;
    use crate::minecraft::{CatalogEntry, InstalledVersion};
    use crate::model::{Platform, Source};
    use crate::prefs::Sort;
    use serde_json::json;

    fn game(value: serde_json::Value) -> Game {
        serde_json::from_value(value).unwrap()
    }

    fn sample(id: &str, title: &str, source: &str, favorite: bool) -> Game {
        game(json!({
            "id": id,
            "title": title,
            "source": source,
            "install_dir": format!("/games/{id}"),
            "platform": "linux",
            "favorite": favorite,
            "playtime_min": 10
        }))
    }

    #[test]
    fn importa_json_legacy_y_deja_respaldo() {
        let dir = std::env::temp_dir().join(format!(
            "auera-db-migrate-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("library.json"),
            serde_json::to_string(&vec![sample("steam:1", "Alpha", "steam", true)]).unwrap(),
        )
        .unwrap();
        std::fs::write(
            dir.join("folders.json"),
            r#"{"folders":[{"id":"folder-1","name":"Favoritos","games":["steam:1"]}]}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("prefs.json"),
            r#"{"sort":"manual","library_order":["steam:1"],"rail_order":[]}"#,
        )
        .unwrap();

        let db = Database::open_at(&dir.join("auera.db")).unwrap();
        let games = db.load_games().unwrap();
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].title, "Alpha");
        assert_eq!(games[0].source, Source::Steam);
        assert_eq!(games[0].platform, Platform::Linux);
        assert!(games[0].favorite);

        let folders = db.load_folders().unwrap();
        assert_eq!(folders.len(), 1);
        assert_eq!(folders[0].games, ["steam:1"]);

        let prefs = db.load_prefs().unwrap();
        assert_eq!(prefs.sort, Sort::Manual);
        assert_eq!(prefs.library_order, ["steam:1"]);
        assert!(dir.join("library.json.bak").is_file());
        assert!(dir.join("folders.json.bak").is_file());
        assert!(dir.join("prefs.json.bak").is_file());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn migra_esquema_v2_con_columnas_de_sincronizacion() {
        let dir = std::env::temp_dir().join(format!(
            "auera-db-v2-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("auera.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                r#"
                CREATE TABLE folders (
                    id TEXT PRIMARY KEY NOT NULL,
                    name TEXT NOT NULL COLLATE NOCASE
                );
                CREATE TABLE folder_games (
                    folder_id TEXT NOT NULL,
                    game_id TEXT NOT NULL,
                    position INTEGER NOT NULL,
                    PRIMARY KEY (folder_id, game_id)
                );
                CREATE TABLE prefs (
                    id INTEGER PRIMARY KEY,
                    sort TEXT NOT NULL DEFAULT 'recent',
                    source TEXT,
                    platform TEXT,
                    favorites_only INTEGER NOT NULL DEFAULT 0,
                    library_order TEXT NOT NULL DEFAULT '[]',
                    rail_order TEXT NOT NULL DEFAULT '[]'
                );
                INSERT INTO prefs (id) VALUES (1);
                INSERT INTO folders (id, name) VALUES ('folder-1', 'Favoritos');
                PRAGMA user_version = 2;
                "#,
            )
            .unwrap();
        }

        let db = Database::open_at(&path).unwrap();
        let folders = db.load_folders().unwrap();
        assert_eq!(folders.len(), 1);
        assert_eq!(folders[0].sync_updated_at, 0);
        assert_eq!(db.load_prefs().unwrap().sync_updated_at, 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn consulta_se_deserializa_desde_la_interfaz() {
        let query: GameQuery = serde_json::from_value(json!({
            "text": "rocket",
            "source": "steam",
            "platform": "windows",
            "favoritesOnly": true,
            "sort": "manual",
            "folderId": "folder-1",
            "libraryOrder": ["steam:1"]
        }))
        .unwrap();
        assert_eq!(query.text, "rocket");
        assert_eq!(query.source.as_deref(), Some("steam"));
        assert_eq!(query.platform.as_deref(), Some("windows"));
        assert!(query.favorites_only);
        assert_eq!(query.sort, "manual");
        assert_eq!(query.folder_id.as_deref(), Some("folder-1"));
        assert_eq!(query.library_order, ["steam:1"]);
        assert!(!query.include_minecraft);
    }

    #[test]
    fn consulta_filtra_por_texto_fuente_y_favorito() {
        let db = Database::open_memory().unwrap();
        db.sync_games(&[
            sample("steam:1", "Rocket League", "steam", true),
            sample("epic:2", "Rocket Arena", "epic", false),
            sample("steam:3", "Control", "steam", false),
        ])
        .unwrap();

        let mut query = GameQuery {
            text: "rocket".to_string(),
            source: Some("steam".to_string()),
            favorites_only: true,
            ..GameQuery::default()
        };
        let games = db.query_games(&query).unwrap();
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].id, "steam:1");

        query.favorites_only = false;
        query.source = Some("folders".to_string());
        let games = db.query_games(&query).unwrap();
        assert!(games.is_empty());
    }

    #[test]
    fn sincronizar_elimina_los_juegos_que_ya_no_existen() {
        let db = Database::open_memory().unwrap();
        db.sync_games(&[sample("steam:1", "Alpha", "steam", false)])
            .unwrap();
        db.sync_games(&[sample("steam:2", "Beta", "steam", false)])
            .unwrap();
        let games = db.load_games().unwrap();
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].id, "steam:2");
    }

    #[test]
    fn consulta_filtra_por_carpeta_y_ordena_por_nombre() {
        let db = Database::open_memory().unwrap();
        let mut alpha = sample("steam:1", "Zeta", "steam", false);
        alpha.playtime_min = 90;
        let mut beta = sample("steam:2", "Alpha", "steam", false);
        beta.last_played = Some(20);
        db.sync_games(&[alpha, beta]).unwrap();
        db.sync_folders(&[Folder {
            id: "folder-1".to_string(),
            name: "Favoritos".to_string(),
            games: vec!["steam:1".to_string()],
            sync_updated_at: 0,
        }])
        .unwrap();

        let mut query = GameQuery {
            folder_id: Some("folder-1".to_string()),
            sort: "name".to_string(),
            ..GameQuery::default()
        };
        let games = db.query_games(&query).unwrap();
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].id, "steam:1");

        query.folder_id = None;
        query.sort = "playtime".to_string();
        let games = db.query_games(&query).unwrap();
        assert_eq!(games[0].id, "steam:1");

        query.sort = "recent".to_string();
        let games = db.query_games(&query).unwrap();
        assert_eq!(games[0].id, "steam:2");
    }

    #[test]
    fn persiste_logros_y_versiones_minecraft() {
        let db = Database::open_memory().unwrap();
        let achievements = Achievements {
            app_id: 730,
            total: 1,
            unlocked: 1,
            items: vec![Achievement {
                id: "ACH_WIN_ONE_GAME".into(),
                title: "Ganar una partida".into(),
                description: "Gana una partida.".into(),
                hidden: false,
                unlocked: true,
                unlocked_at: Some(1733685543),
                icon: Some("https://example.test/icon.jpg".into()),
                icon_gray: None,
                icon_path: None,
            }],
        };
        db.save_achievements(&achievements).unwrap();
        let loaded = db.load_achievements(730).unwrap().unwrap();
        assert_eq!(loaded.app_id, 730);
        assert_eq!(loaded.unlocked, 1);
        assert_eq!(loaded.items[0].id, "ACH_WIN_ONE_GAME");
        assert_eq!(loaded.items[0].unlocked_at, Some(1733685543));
        assert!(db.load_achievements(1).unwrap().is_none());

        let versions = vec![
            InstalledVersion {
                id: "1.21.1".into(),
                kind: "release".into(),
                loader: "Vanilla".into(),
                release_time: Some("2024-08-08T12:24:45+00:00".into()),
                parent: None,
                has_jar: true,
            },
            InstalledVersion {
                id: "fabric-loader-0.16.5-1.21.1".into(),
                kind: "release".into(),
                loader: "Fabric".into(),
                release_time: None,
                parent: Some("1.21.1".into()),
                has_jar: true,
            },
        ];
        db.save_minecraft_versions(&versions).unwrap();
        let loaded = db.load_minecraft_versions().unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].id, "1.21.1");
        assert_eq!(loaded[1].parent.as_deref(), Some("1.21.1"));

        let entries = vec![CatalogEntry {
            id: "0.16.5".into(),
            label: "0.16.5".into(),
            game_version: Some("1.21.1".into()),
        }];
        db.save_minecraft_catalog("fabric", "1.21.1", &entries)
            .unwrap();
        let loaded = db
            .load_minecraft_catalog("fabric", "1.21.1")
            .unwrap()
            .unwrap();
        assert_eq!(loaded[0].id, "0.16.5");
        assert!(db
            .load_minecraft_catalog("forge", "1.21.1")
            .unwrap()
            .is_none());
    }

    #[test]
    fn preferencias_ida_y_vuelta() {
        let db = Database::open_memory().unwrap();
        let prefs = Prefs {
            sort: Sort::Manual,
            source: Some(Source::Steam),
            platform: Some(Platform::Windows),
            favorites_only: true,
            library_order: vec!["steam:1".to_string()],
            rail_order: vec!["steam:2".to_string()],
            sync_updated_at: 123,
        };
        db.save_prefs(&prefs).unwrap();
        assert_eq!(db.load_prefs().unwrap(), prefs);
    }

    #[test]
    fn reset_borra_el_archivo_y_lo_recrea_vacio() {
        let dir = std::env::temp_dir().join(format!(
            "auera-db-reset-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("auera.db");
        let db = Database::open_at(&path).unwrap();
        db.sync_games(&[sample("steam:1", "Alpha", "steam", false)])
            .unwrap();
        db.save_prefs(&Prefs {
            sort: Sort::Manual,
            ..Prefs::default()
        })
        .unwrap();
        assert!(path.is_file());

        db.reset().unwrap();

        assert!(path.is_file());
        assert!(db.load_games().unwrap().is_empty());
        assert_eq!(db.load_prefs().unwrap(), Prefs::default());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn reset_vacia_la_base_en_memoria() {
        let db = Database::open_memory().unwrap();
        db.sync_games(&[sample("steam:1", "Alpha", "steam", false)])
            .unwrap();
        db.reset().unwrap();
        assert!(db.load_games().unwrap().is_empty());
    }

    #[test]
    fn juego_ida_y_vuelta_con_todas_las_columnas() {
        let db = Database::open_memory().unwrap();
        let mut original = sample("steam:1", "Alpha", "steam", true);
        original.app_id = Some(730);
        original.executable = Some("/games/Alpha/alpha.exe".into());
        original.manual_exe = true;
        original.platform = Platform::Windows;
        original.platform_locked = true;
        original.blocked = true;
        original.prefix = Some("/prefixes/alpha".into());
        original.proton = Some("GE-Proton9-20".into());
        original.size_bytes = Some(12_345_678_901);
        original.playtime_min = 321;
        original.last_played = Some(123456);
        original.last_session_min = 45;
        original.favorite_updated_at = 999;
        original.art.hero = Some("/art/hero.png".into());
        original.art.cover = Some("/art/cover.png".into());
        original.art.logo = Some("/art/logo.png".into());
        original.art.icon = Some("/art/icon.png".into());
        original.art.background = Some("/art/background.png".into());
        original.art.urls.hero = Some("https://cdn.example/hero.jpg".into());
        original.art.urls.cover = Some("https://cdn.example/cover.png".into());
        original.art.urls.logo = Some("https://cdn.example/logo.png".into());
        original.art.urls.icon = Some("https://cdn.example/icon.png".into());
        original.art.urls.background = Some("https://cdn.example/bg.jpg".into());
        original.sgdb_id = Some(55);
        original.rawg_id = Some(66);
        original.art_rev = 7;
        original.banner_background = true;
        original.tier = Tier::Gold;
        original.bg_x = 0.25;
        original.bg_y = -0.5;
        original.bg_zoom = 1.75;
        original.accent = Some("#c49cff".into());
        original.sync_updated_at = 444;
        original.custom_title = true;

        db.sync_games(&[original.clone()]).unwrap();
        let loaded = db.load_games().unwrap();
        assert_eq!(loaded.len(), 1);
        let game = &loaded[0];
        assert_eq!(game.id, original.id);
        assert_eq!(game.title, original.title);
        assert_eq!(game.source, original.source);
        assert_eq!(game.app_id, Some(730));
        assert_eq!(game.executable, original.executable);
        assert!(game.manual_exe);
        assert_eq!(game.install_dir, original.install_dir);
        assert_eq!(game.platform, Platform::Windows);
        assert!(game.platform_locked);
        assert!(game.blocked);
        assert_eq!(game.prefix, original.prefix);
        assert_eq!(game.proton, original.proton);
        assert_eq!(game.size_bytes, original.size_bytes);
        assert_eq!(game.playtime_min, original.playtime_min);
        assert_eq!(game.last_played, original.last_played);
        assert_eq!(game.last_session_min, original.last_session_min);
        assert!(game.favorite);
        assert_eq!(game.favorite_updated_at, 999);
        assert_eq!(game.art, original.art);
        assert_eq!(game.sgdb_id, Some(55));
        assert_eq!(game.rawg_id, Some(66));
        assert_eq!(game.art_rev, 7);
        assert!(game.banner_background);
        assert_eq!(game.tier, Tier::Gold);
        assert_eq!(game.bg_x, 0.25);
        assert_eq!(game.bg_y, -0.5);
        assert_eq!(game.bg_zoom, 1.75);
        assert_eq!(game.accent.as_deref(), Some("#c49cff"));
        assert_eq!(game.sync_updated_at, 444);
        assert!(game.custom_title);
    }

    #[test]
    fn migra_tabla_de_juegos_con_payload_json() {
        let dir = std::env::temp_dir().join(format!(
            "auera-db-games-v3-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("auera.db");
        let game = sample("steam:1", "Alpha", "steam", true);
        let payload = serde_json::to_string(&game).unwrap();
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                r#"
                CREATE TABLE games (
                    id TEXT PRIMARY KEY NOT NULL,
                    title TEXT NOT NULL COLLATE NOCASE,
                    source TEXT NOT NULL,
                    platform TEXT NOT NULL,
                    favorite INTEGER NOT NULL DEFAULT 0,
                    playtime_min INTEGER NOT NULL DEFAULT 0,
                    last_played INTEGER,
                    size_bytes INTEGER,
                    tier TEXT NOT NULL DEFAULT 'unknown',
                    install_dir TEXT NOT NULL,
                    executable TEXT,
                    payload TEXT NOT NULL
                );
                PRAGMA user_version = 3;
                "#,
            )
            .unwrap();
            conn.execute(
                "INSERT INTO games (id, title, source, platform, favorite, playtime_min,
                 install_dir, payload) VALUES (?1, ?2, 'steam', 'linux', 1, 10, '/games/steam:1', ?3)",
                params!["steam:1", "Alpha", payload],
            )
            .unwrap();
        }

        let db = Database::open_at(&path).unwrap();
        let games = db.load_games().unwrap();
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].title, "Alpha");
        assert!(games[0].favorite);
        assert_eq!(games[0].playtime_min, 10);
        assert_eq!(games[0].source, Source::Steam);
        assert_eq!(games[0].accent, None);
        let conn = db.lock().unwrap();
        let mut stmt = conn.prepare("PRAGMA table_info(games)").unwrap();
        let columns: Vec<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        assert!(!columns.iter().any(|name| name == "payload"));
        assert!(columns.iter().any(|name| name == "accent"));
        assert!(columns.iter().any(|name| name == "art_hero_url"));
        assert!(columns.iter().any(|name| name == "art_background_url"));
        assert!(columns.iter().any(|name| name == "sync_updated_at"));
        assert!(columns.iter().any(|name| name == "custom_title"));
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        drop(stmt);
        drop(conn);
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn persiste_los_juegos_borrados_en_meta() {
        let db = Database::open_memory().unwrap();
        assert!(db.load_deleted_games().unwrap().is_empty());
        let mut deleted = HashMap::new();
        deleted.insert("steam:1".to_string(), 1234);
        db.save_deleted_games(&deleted).unwrap();
        assert_eq!(db.load_deleted_games().unwrap(), deleted);
        db.save_deleted_games(&HashMap::new()).unwrap();
        assert!(db.load_deleted_games().unwrap().is_empty());
    }
}
