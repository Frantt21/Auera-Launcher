use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde_json::Value;

use super::{detect_platform, home_dir};
use crate::model::{Game, Source};

/// Juego instalado según la base de Hydra. Los prefijos se resuelven aparte,
/// porque Hydra puede apuntar a un compatdata de Steam o a un prefijo propio.
#[derive(Debug, Clone)]
pub struct HydraGame {
    pub object_id: String,
    pub shop: String,
    pub title: String,
    pub executable: PathBuf,
    pub wine_prefix: Option<PathBuf>,
    pub proton_path: Option<PathBuf>,
    pub steam_shortcut: Option<u32>,
    pub playtime_min: u64,
    pub last_played: Option<i64>,
}

/// Entrada de la biblioteca de Hydra sin exigir que esté instalada.
#[derive(Debug, Clone)]
pub struct HydraEntry {
    pub object_id: String,
    pub title: String,
}

/// Hydra guarda su biblioteca en LevelDB (`hydra-db`), sin formato público.
/// Se leen los JSON de los segmentos y se validan las rutas contra el disco.
pub fn scan(out: &mut Vec<Game>) {
    for entry in installed() {
        out.push(to_game(entry));
    }
}

/// Entradas instaladas, con caché por huella de la base: la detección de
/// prefijos las consulta juego a juego.
pub fn installed() -> Vec<HydraGame> {
    static CACHE: OnceLock<Mutex<(u64, Vec<HydraGame>)>> = OnceLock::new();
    let stamp = fingerprint();
    let cache = CACHE.get_or_init(|| Mutex::new((0, Vec::new())));
    let mut guard = cache.lock().unwrap();
    if guard.0 == stamp && !guard.1.is_empty() {
        return guard.1.clone();
    }
    let games = read_all();
    *guard = (stamp, games.clone());
    games
}

pub fn launcher_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![home_dir().join(".config/hydralauncher")];
    if let Some(data) = dirs::data_dir() {
        dirs.push(data.join("hydralauncher"));
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        dirs.push(PathBuf::from(&appdata).join("hydra"));
        dirs.push(PathBuf::from(appdata).join("hydralauncher"));
    }
    dirs
}

fn data_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for base in launcher_dirs() {
        dirs.push(base.join("hydra-db"));
        dirs.push(base.join("leveldb"));
    }
    dirs
}

fn db_files() -> Vec<PathBuf> {
    let mut files = Vec::new();
    for root in data_dirs() {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default();
            if matches!(ext, "ldb" | "log") {
                files.push(path);
            }
        }
    }
    files
}

/// Suma de tamaño y fecha de los segmentos: si Hydra instala algo, cambia.
fn fingerprint() -> u64 {
    db_files()
        .iter()
        .filter_map(|path| std::fs::metadata(path).ok())
        .map(|meta| {
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            meta.len() ^ modified
        })
        .fold(0, u64::wrapping_add)
}

fn read_all() -> Vec<HydraGame> {
    let mut found = Vec::new();
    for path in db_files() {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        for game in read_games(&bytes) {
            merge_entry(&mut found, game);
        }
    }
    found
}

/// Los registros de LevelDB mezclan JSON con bytes binarios y no todos empiezan
/// por el mismo campo: los de tienda abren con `canonicalId` y los personales
/// con `title`. Se intenta parsear desde cada `{` y se salta el objeto entero
/// cuando es válido, así se recorren los segmentos una sola vez.
fn read_games(bytes: &[u8]) -> Vec<HydraGame> {
    let mut games: Vec<HydraGame> = Vec::new();
    each_object(bytes, |value| {
        if let Some(game) = to_entry(value) {
            merge_entry(&mut games, game);
        }
    });
    games
}

/// Biblioteca completa: sirve para emparejar un juego de carpeta con su prefijo.
pub fn entries() -> Vec<HydraEntry> {
    static CACHE: OnceLock<Mutex<(u64, Vec<HydraEntry>)>> = OnceLock::new();
    let stamp = fingerprint();
    let cache = CACHE.get_or_init(|| Mutex::new((0, Vec::new())));
    let mut guard = cache.lock().unwrap();
    if guard.0 == stamp && !guard.1.is_empty() {
        return guard.1.clone();
    }
    let mut found: Vec<HydraEntry> = Vec::new();
    for path in db_files() {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        each_object(&bytes, |value| {
            let Some(entry) = to_header(value) else {
                return;
            };
            if !found.iter().any(|seen| seen.object_id == entry.object_id) {
                found.push(entry);
            }
        });
    }
    *guard = (stamp, found.clone());
    found
}

fn to_header(value: &Value) -> Option<HydraEntry> {
    if value.get("isDeleted").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    Some(HydraEntry {
        title: value.get("title")?.as_str()?.to_string(),
        object_id: value.get("objectId")?.as_str()?.to_string(),
    })
}

/// Recorre los objetos JSON de los segmentos saltando el binario de LevelDB.
fn each_object(bytes: &[u8], mut visit: impl FnMut(&Value)) {
    let text = String::from_utf8_lossy(bytes);
    let mut index = 0;
    while let Some(offset) = text[index..].find('{') {
        let start = index + offset;
        let mut stream = serde_json::Deserializer::from_str(&text[start..]).into_iter::<Value>();
        match stream.next() {
            Some(Ok(value)) => {
                index = start + stream.byte_offset().max(1);
                visit(&value);
            }
            _ => index = start + 1,
        }
    }
}

/// Los segmentos repiten el mismo juego al cambiar el tiempo jugado: gana el
/// registro más reciente.
fn merge_entry(games: &mut Vec<HydraGame>, fresh: HydraGame) {
    match games.iter_mut().find(|g| g.object_id == fresh.object_id) {
        Some(existing) => {
            if fresh.last_played.unwrap_or(0) >= existing.last_played.unwrap_or(0) {
                *existing = fresh;
            }
        }
        None => games.push(fresh),
    }
}

fn to_entry(value: &Value) -> Option<HydraGame> {
    if value.get("isDeleted").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let title = value.get("title")?.as_str()?.to_string();
    let object_id = value.get("objectId")?.as_str()?.to_string();
    let shop = value.get("shop").and_then(Value::as_str).unwrap_or("hydra");

    let executable = PathBuf::from(value.get("executablePath")?.as_str()?);
    if !executable.is_file() {
        return None;
    }

    Some(HydraGame {
        wine_prefix: path_field(value, "winePrefixPath").filter(|p| p.is_dir()),
        proton_path: path_field(value, "protonPath"),
        steam_shortcut: value
            .get("steamShortcutAppId")
            .and_then(Value::as_u64)
            .and_then(|id| u32::try_from(id).ok()),
        object_id,
        shop: shop.to_string(),
        title,
        executable,
        playtime_min: value
            .get("playTimeInMilliseconds")
            .and_then(Value::as_f64)
            .map(|ms| (ms / 60_000.0) as u64)
            .unwrap_or(0),
        last_played: value
            .get("lastTimePlayed")
            .and_then(Value::as_str)
            .and_then(parse_timestamp),
    })
}

fn path_field(value: &Value, key: &str) -> Option<PathBuf> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(PathBuf::from)
}

fn to_game(entry: HydraGame) -> Game {
    let install_dir = entry
        .executable
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();

    let mut game = Game::new(
        format!("hydra:{}:{}", entry.shop, entry.object_id),
        entry.title,
        Source::Hydra,
        install_dir,
    );
    game.app_id = entry.object_id.parse().ok();
    game.platform = detect_platform(Some(&entry.executable));
    game.executable = Some(entry.executable);
    game.playtime_min = entry.playtime_min;
    game.last_played = entry.last_played;
    game
}

/// `2026-11-23T05:43:51.712Z` a segundos UNIX.
fn parse_timestamp(raw: &str) -> Option<i64> {
    let (date, time) = raw.split_once('T')?;
    let mut parts = date.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;

    let mut clock = time.split(':');
    let hour: i64 = clock.next()?.parse().ok()?;
    let minute: i64 = clock.next()?.parse().ok()?;
    let second: f64 = clock.next()?.trim_end_matches('Z').parse().ok()?;

    // Días desde 1970 con el algoritmo civil de Howard Hinnant.
    let adjusted_year = year - i64::from(month <= 2);
    let era = adjusted_year.div_euclid(400);
    let year_of_era = adjusted_year - era * 400;
    let shifted_month = (month + 9) % 12;
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;

    Some(days * 86_400 + hour * 3_600 + minute * 60 + second as i64)
}


#[cfg(test)]
mod tests {
    use super::*;

    fn object(id: &str, start: &str, exe: &str, extra: &str) -> String {
        format!(
            "{{{start}\"title\":\"Juego ñ\",\"objectId\":\"{id}\",\"shop\":\"custom\",\"executablePath\":\"{exe}\",\"playTimeInMilliseconds\":600000{extra}}}",
        )
    }

    #[test]
    fn lee_tienda_y_juego_personal() {
        let exe = std::env::current_exe().unwrap().to_string_lossy().to_string();
        let raw = format!(
            "ruido\u{1}\u{2}{}{}",
            object("a", "\"canonicalId\":\"228980\",", &exe, ",\"lastTimePlayed\":\"2026-11-29T10:00:00.000Z\""),
            object("b", "", &exe, ",\"lastTimePlayed\":\"2026-11-30T10:00:00.000Z\"")
        );
        let games = read_games(raw.as_bytes());
        assert_eq!(games.len(), 2);
    }

    #[test]
    fn ignora_borrados_y_gana_el_registro_reciente() {
        let exe = std::env::current_exe().unwrap().to_string_lossy().to_string();
        let raw = format!(
            "{}{}{}",
            object("a", "", &exe, ",\"lastTimePlayed\":\"2026-11-29T10:00:00.000Z\""),
            object("a", "", &exe, ",\"isDeleted\":true"),
            object("a", "", &exe, ",\"lastTimePlayed\":\"2026-11-30T10:00:00.000Z\",\"playTimeInMilliseconds\":900000")
        );
        let games = read_games(raw.as_bytes());
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].playtime_min, 15);
    }
}
