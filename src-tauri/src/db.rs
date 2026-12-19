use std::collections::HashSet;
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
use crate::model::Game;
use crate::prefs::Prefs;

const SCHEMA_VERSION: i64 = 3;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS games (
    id TEXT PRIMARY KEY NOT NULL,
    title TEXT NOT NULL COLLATE NOCASE,
    source TEXT NOT NULL,
    platform TEXT NOT NULL,
    favorite INTEGER NOT NULL DEFAULT 0 CHECK (favorite IN (0, 1)),
    playtime_min INTEGER NOT NULL DEFAULT 0,
    last_played INTEGER,
    size_bytes INTEGER,
    tier TEXT NOT NULL DEFAULT 'unknown',
    install_dir TEXT NOT NULL,
    executable TEXT,
    payload TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_games_source ON games(source);
CREATE INDEX IF NOT EXISTS idx_games_platform ON games(platform);
CREATE INDEX IF NOT EXISTS idx_games_favorite ON games(favorite);
CREATE INDEX IF NOT EXISTS idx_games_title ON games(title COLLATE NOCASE);
CREATE INDEX IF NOT EXISTS idx_games_recent ON games(last_played DESC);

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
                Err(error) => eprintln!("No se pudo leer un juego de la base de datos: {error}"),
            }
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
        let mut stmt = conn
            .prepare(
                r#"
                SELECT payload FROM games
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
                ORDER BY
                  CASE WHEN ?7 = 'name' THEN title END COLLATE NOCASE ASC,
                  CASE WHEN ?7 = 'recent' THEN COALESCE(last_played, 0) END DESC,
                  CASE WHEN ?7 = 'playtime' THEN playtime_min END DESC,
                  CASE WHEN ?7 = 'size' THEN COALESCE(size_bytes, 0) END DESC,
                  title COLLATE NOCASE ASC
                "#,
            )
            .map_err(|error| error.to_string())?;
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
                ],
                |row| row.get::<_, String>(0),
            )
            .map_err(|error| error.to_string())?;
        let mut games = Vec::new();
        for row in rows {
            let raw = row.map_err(|error| error.to_string())?;
            match serde_json::from_str::<Game>(&raw) {
                Ok(game) => games.push(game),
                Err(error) => eprintln!("No se pudo leer un juego de la base de datos: {error}"),
            }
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
    migrate_schema(conn)?;
    if version != SCHEMA_VERSION {
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn migrate_schema(conn: &Connection) -> Result<(), String> {
    for (table, column) in [("folders", "updated_at"), ("prefs", "updated_at")] {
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
                &format!("ALTER TABLE {table} ADD COLUMN {column} INTEGER NOT NULL DEFAULT 0"),
                [],
            )
            .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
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

fn upsert_game(conn: &Connection, game: &Game) -> rusqlite::Result<()> {
    let payload = serde_json::to_string(game)
        .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
    let source = encode_key(&game.source);
    let platform = encode_key(&game.platform);
    let tier = encode_key(&game.tier);
    let install_dir = game.install_dir.to_string_lossy().into_owned();
    let executable = game
        .executable
        .as_ref()
        .map(|path| path.to_string_lossy().into_owned());
    let playtime = game.playtime_min.min(i64::MAX as u64) as i64;
    let size = game
        .size_bytes
        .map(|value| value.min(i64::MAX as u64) as i64);
    conn.execute(
        "INSERT INTO games
            (id, title, source, platform, favorite, playtime_min, last_played,
             size_bytes, tier, install_dir, executable, payload)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT(id) DO UPDATE SET
            title = excluded.title,
            source = excluded.source,
            platform = excluded.platform,
            favorite = excluded.favorite,
            playtime_min = excluded.playtime_min,
            last_played = excluded.last_played,
            size_bytes = excluded.size_bytes,
            tier = excluded.tier,
            install_dir = excluded.install_dir,
            executable = excluded.executable,
            payload = excluded.payload",
        params![
            game.id,
            game.title,
            source,
            platform,
            game.favorite as i64,
            playtime,
            game.last_played,
            size,
            tier,
            install_dir,
            executable,
            payload,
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
}
