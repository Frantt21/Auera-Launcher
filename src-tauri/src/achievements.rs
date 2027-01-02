use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::Lang;
use crate::model::{Game, Source};
use crate::scan::steam_roots;
use crate::vdf;

mod local;

const STEAM_ID64_BASE: u64 = 76_561_197_960_265_728;
const ICON_CDN: &str = "https://cdn.cloudflare.steamstatic.com/steamcommunity/public/images/apps";

const TYPE_NONE: u8 = 0x00;
const TYPE_STRING: u8 = 0x01;
const TYPE_INT32: u8 = 0x02;
const TYPE_FLOAT32: u8 = 0x03;
const TYPE_POINTER: u8 = 0x04;
const TYPE_WSTRING: u8 = 0x05;
const TYPE_COLOR: u8 = 0x06;
const TYPE_UINT64: u8 = 0x07;
const TYPE_END: u8 = 0x08;
const TYPE_INT64: u8 = 0x0a;
const TYPE_END_ALT: u8 = 0x0b;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Achievement {
    pub id: String,
    pub title: String,
    pub description: String,
    pub hidden: bool,
    pub unlocked: bool,
    pub unlocked_at: Option<i64>,
    pub icon: Option<String>,
    pub icon_gray: Option<String>,
    #[serde(skip)]
    pub icon_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Achievements {
    pub app_id: u32,
    pub total: usize,
    pub unlocked: usize,
    pub items: Vec<Achievement>,
}

#[derive(Debug, Clone, PartialEq)]
enum Kv {
    Map(BTreeMap<String, Kv>),
    Str(String),
    Int(i32),
    UInt(u64),
    Float(f32),
    Int64(i64),
}

impl Kv {
    fn as_map(&self) -> Option<&BTreeMap<String, Kv>> {
        match self {
            Kv::Map(map) => Some(map),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Kv::Str(value) => Some(value),
            _ => None,
        }
    }

    fn as_u32(&self) -> Option<u32> {
        match self {
            Kv::Int(value) => Some(*value as u32),
            Kv::UInt(value) => Some(*value as u32),
            Kv::Int64(value) => Some(*value as u32),
            _ => None,
        }
    }

    fn as_u64(&self) -> Option<u64> {
        match self {
            Kv::UInt(value) => Some(*value),
            Kv::Int(value) => Some(*value as u32 as u64),
            Kv::Int64(value) => Some(*value as u64),
            _ => None,
        }
    }

    fn truthy(&self) -> bool {
        match self {
            Kv::Int(value) => *value != 0,
            Kv::UInt(value) => *value != 0,
            Kv::Int64(value) => *value != 0,
            Kv::Str(value) => value == "1" || value.eq_ignore_ascii_case("true"),
            _ => false,
        }
    }
}

fn get<'a>(map: &'a BTreeMap<String, Kv>, key: &str) -> Option<&'a Kv> {
    map.get(key)
}

fn get_map<'a>(map: &'a BTreeMap<String, Kv>, key: &str) -> Option<&'a BTreeMap<String, Kv>> {
    get(map, key).and_then(Kv::as_map)
}

fn get_str<'a>(map: &'a BTreeMap<String, Kv>, key: &str) -> Option<&'a str> {
    get(map, key).and_then(Kv::as_str)
}

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn byte(&mut self) -> Result<u8, String> {
        let value = *self
            .bytes
            .get(self.pos)
            .ok_or_else(|| "KeyValues binario incompleto".to_string())?;
        self.pos += 1;
        Ok(value)
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(count)
            .ok_or_else(|| "KeyValues binario inválido".to_string())?;
        let slice = self
            .bytes
            .get(self.pos..end)
            .ok_or_else(|| "KeyValues binario incompleto".to_string())?;
        self.pos = end;
        Ok(slice)
    }

    fn cstr(&mut self) -> Result<String, String> {
        let end = self.bytes[self.pos..]
            .iter()
            .position(|byte| *byte == 0)
            .map(|offset| self.pos + offset)
            .ok_or_else(|| "Cadena KeyValues sin terminar".to_string())?;
        let value = String::from_utf8_lossy(&self.bytes[self.pos..end]).to_string();
        self.pos = end + 1;
        Ok(value)
    }

    fn wstr(&mut self) -> Result<String, String> {
        let mut units = Vec::new();
        loop {
            let raw = self.take(2)?;
            let unit = u16::from_le_bytes([raw[0], raw[1]]);
            if unit == 0 {
                break;
            }
            units.push(unit);
        }
        Ok(String::from_utf16_lossy(&units))
    }

    fn i32(&mut self) -> Result<i32, String> {
        let raw = self.take(4)?;
        Ok(i32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]))
    }

    fn u64(&mut self) -> Result<u64, String> {
        let raw = self.take(8)?;
        Ok(u64::from_le_bytes([
            raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
        ]))
    }

    fn i64(&mut self) -> Result<i64, String> {
        let raw = self.take(8)?;
        Ok(i64::from_le_bytes([
            raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
        ]))
    }

    fn f32(&mut self) -> Result<f32, String> {
        let raw = self.take(4)?;
        Ok(f32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]))
    }
}

fn parse_binary(bytes: &[u8]) -> Result<Kv, String> {
    let mut cursor = Cursor::new(bytes);
    let mut map = BTreeMap::new();
    while cursor.pos < cursor.bytes.len() {
        let kind = cursor.byte()?;
        if kind == TYPE_END || kind == TYPE_END_ALT {
            break;
        }
        parse_entry(&mut cursor, kind, &mut map)?;
    }
    Ok(Kv::Map(map))
}

fn parse_map(cursor: &mut Cursor<'_>) -> Result<Kv, String> {
    let mut map = BTreeMap::new();
    loop {
        let kind = cursor.byte()?;
        if kind == TYPE_END || kind == TYPE_END_ALT {
            return Ok(Kv::Map(map));
        }
        parse_entry(cursor, kind, &mut map)?;
    }
}

fn parse_entry(
    cursor: &mut Cursor<'_>,
    kind: u8,
    map: &mut BTreeMap<String, Kv>,
) -> Result<(), String> {
    let key = cursor.cstr()?;
    let value = match kind {
        TYPE_NONE => parse_map(cursor)?,
        TYPE_STRING => Kv::Str(cursor.cstr()?),
        TYPE_WSTRING => Kv::Str(cursor.wstr()?),
        TYPE_INT32 | TYPE_POINTER | TYPE_COLOR => Kv::Int(cursor.i32()?),
        TYPE_FLOAT32 => Kv::Float(cursor.f32()?),
        TYPE_UINT64 => Kv::UInt(cursor.u64()?),
        TYPE_INT64 => Kv::Int64(cursor.i64()?),
        _ => return Err(format!("Tipo KeyValues desconocido 0x{kind:02x}")),
    };
    map.insert(key, value);
    Ok(())
}

struct Definition {
    group: u32,
    bit: u32,
    id: String,
    title: String,
    description: String,
    hidden: bool,
    icon: Option<String>,
    icon_gray: Option<String>,
}

#[derive(Default)]
struct UserGroup {
    data: u32,
    times: BTreeMap<u32, i64>,
}

pub fn app_id_for(game: &Game) -> Option<u32> {
    if game.source != Source::Steam {
        return game.app_id.filter(|app_id| *app_id > 0);
    }
    game.app_id.or_else(|| {
        game.id
            .strip_prefix("steam:")
            .and_then(|id| id.parse::<u32>().ok())
    })
}

pub fn for_game(game: &Game, lang: Lang) -> Option<Achievements> {
    if game.source == Source::Steam {
        let app_id = app_id_for(game)?;
        return load(app_id, lang);
    }
    local::for_game(game, lang)
}

pub fn load(app_id: u32, lang: Lang) -> Option<Achievements> {
    let roots = steam_roots();
    let schema_path = find_schema(&roots, app_id)?;
    let schema_bytes = std::fs::read(schema_path).ok()?;
    let schema = parse_binary(&schema_bytes).ok()?;
    let definitions = read_definitions(&schema, app_id, lang);
    if definitions.is_empty() {
        return None;
    }

    let user_file = find_user_file(&roots, app_id);
    let progress = user_file
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| parse_binary(&bytes).ok())
        .map(|root| read_progress(&root))
        .unwrap_or_default();

    let mut items: Vec<Achievement> = definitions
        .into_iter()
        .map(|def| {
            let state = progress.get(&def.group.to_string());
            let bit_mask = 1u32.checked_shl(def.bit).unwrap_or(0);
            let timed = state.and_then(|group| group.times.get(&def.bit).copied());
            let unlocked = state
                .map(|group| group.data & bit_mask != 0)
                .unwrap_or(false)
                || timed.is_some();
            Achievement {
                id: def.id,
                title: def.title,
                description: def.description,
                hidden: def.hidden,
                unlocked,
                unlocked_at: timed,
                icon: icon_url(app_id, def.icon.as_deref()),
                icon_gray: icon_url(app_id, def.icon_gray.as_deref()),
                icon_path: None,
            }
        })
        .collect();

    items.sort_by_cached_key(|item| item.title.to_lowercase());
    let unlocked = items.iter().filter(|item| item.unlocked).count();
    Some(Achievements {
        app_id,
        total: items.len(),
        unlocked,
        items,
    })
}

fn read_definitions(schema: &Kv, app_id: u32, lang: Lang) -> Vec<Definition> {
    let Some(root) = schema.as_map() else {
        return Vec::new();
    };
    let Some(app) = get_map(root, &app_id.to_string()) else {
        return Vec::new();
    };
    let Some(stats) = get_map(app, "stats") else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for (group_key, group) in stats {
        let Some(group) = group.as_map() else {
            continue;
        };
        if !get_str(group, "type")
            .map(|kind| kind.eq_ignore_ascii_case("ACHIEVEMENTS"))
            .unwrap_or(false)
        {
            continue;
        }
        let Some(bits) = get_map(group, "bits") else {
            continue;
        };
        let Ok(group_id) = group_key.parse::<u32>() else {
            continue;
        };
        for (bit_key, achievement) in bits {
            let Ok(bit) = bit_key.parse::<u32>() else {
                continue;
            };
            let Some(achievement) = achievement.as_map() else {
                continue;
            };
            let Some(id) = get_str(achievement, "name").map(str::to_string) else {
                continue;
            };
            let display = get_map(achievement, "display");
            let title = localized(display, "name", lang).unwrap_or_else(|| id.clone());
            let description = localized(display, "desc", lang).unwrap_or_default();
            let hidden = display
                .and_then(|map| get(map, "hidden"))
                .map(Kv::truthy)
                .unwrap_or(false);
            let icon = display
                .and_then(|map| get_str(map, "icon"))
                .filter(|value| !value.is_empty())
                .map(str::to_string);
            let icon_gray = display
                .and_then(|map| get_str(map, "icon_gray"))
                .filter(|value| !value.is_empty())
                .map(str::to_string);
            out.push(Definition {
                group: group_id,
                bit,
                id,
                title,
                description,
                hidden,
                icon,
                icon_gray,
            });
        }
    }
    out.sort_by_key(|definition| (definition.group, definition.bit));
    out
}

fn localized(display: Option<&BTreeMap<String, Kv>>, field: &str, lang: Lang) -> Option<String> {
    let value = get(display?, field)?;
    if let Some(text) = value.as_str() {
        return (!text.is_empty()).then(|| text.to_string());
    }
    let translations = value.as_map()?;
    let preferred = match lang {
        Lang::Es => "spanish",
        Lang::En => "english",
    };
    for key in [preferred, "english"] {
        if let Some(text) = get_str(translations, key).filter(|text| !text.is_empty()) {
            return Some(text.to_string());
        }
    }
    translations
        .values()
        .filter_map(Kv::as_str)
        .find(|text| !text.is_empty())
        .map(str::to_string)
}

fn icon_url(app_id: u32, icon: Option<&str>) -> Option<String> {
    let icon = icon?;
    if icon.starts_with("http://") || icon.starts_with("https://") {
        return Some(icon.to_string());
    }
    Some(format!("{ICON_CDN}/{app_id}/{icon}"))
}

fn read_progress(root: &Kv) -> BTreeMap<String, UserGroup> {
    let Some(root) = root.as_map() else {
        return BTreeMap::new();
    };
    let cache = get_map(root, "cache").unwrap_or(root);
    let mut out = BTreeMap::new();
    for (group_key, group) in cache {
        if group_key == "crc" || group_key == "PendingChanges" {
            continue;
        }
        let Some(group) = group.as_map() else {
            continue;
        };
        let data = get(group, "data").and_then(Kv::as_u32).unwrap_or(0);
        let mut times = BTreeMap::new();
        if let Some(table) = get_map(group, "AchievementTimes") {
            for (bit_key, value) in table {
                if let (Ok(bit), Some(stamp)) = (bit_key.parse::<u32>(), value.as_u64()) {
                    times.insert(bit, stamp as i64);
                }
            }
        }
        out.insert(group_key.clone(), UserGroup { data, times });
    }
    out
}

fn schema_dirs(root: &Path) -> Vec<PathBuf> {
    vec![root.join("appcache/stats"), root.join("appcache/stat")]
}

fn find_schema(roots: &[PathBuf], app_id: u32) -> Option<PathBuf> {
    let name = format!("UserGameStatsSchema_{app_id}.bin");
    for root in roots {
        for dir in schema_dirs(root) {
            let path = dir.join(&name);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

fn find_user_file(roots: &[PathBuf], app_id: u32) -> Option<PathBuf> {
    let suffix = format!("_{app_id}.bin");
    let mut candidates = Vec::new();
    for root in roots {
        for dir in schema_dirs(root) {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if !(name.starts_with("UserGameStats_") && name.ends_with(&suffix)) {
                    continue;
                }
                let Some(id3) = name
                    .strip_prefix("UserGameStats_")
                    .and_then(|rest| rest.strip_suffix(&suffix))
                    .and_then(|id| id.parse::<u64>().ok())
                else {
                    continue;
                };
                let modified = entry
                    .metadata()
                    .ok()
                    .and_then(|meta| meta.modified().ok())
                    .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|duration| duration.as_secs())
                    .unwrap_or(0);
                candidates.push((id3, modified, entry.path()));
            }
        }
    }

    if let Some(active) = active_user_id3(roots) {
        return candidates
            .iter()
            .filter(|(id3, _, _)| *id3 == active)
            .max_by_key(|(_, modified, _)| *modified)
            .map(|(_, _, path)| path.clone());
    }
    candidates
        .into_iter()
        .max_by_key(|(_, modified, _)| *modified)
        .map(|(_, _, path)| path)
}

fn active_user_id3(roots: &[PathBuf]) -> Option<u64> {
    let mut best: Option<(u64, u64, bool)> = None;
    for root in roots {
        let path = root.join("config/loginusers.vdf");
        let Ok(raw) = std::fs::read_to_string(path) else {
            continue;
        };
        let Some(node) = vdf::parse(&raw) else {
            continue;
        };
        let Some(users) = node.map("users") else {
            continue;
        };
        for (key, value) in users.iter() {
            let crate::vdf::Node::Map(user) = value else {
                continue;
            };
            let Ok(id64) = key.parse::<u64>() else {
                continue;
            };
            if id64 < STEAM_ID64_BASE {
                continue;
            }
            let stamp = user.u64("timestamp").unwrap_or(0);
            let auto = user.str("AutoLogin") == Some("1");
            let better = best
                .map(|(best_stamp, _, best_auto)| {
                    stamp > best_stamp || (stamp == best_stamp && auto && !best_auto)
                })
                .unwrap_or(true);
            if better {
                best = Some((stamp, id64, auto));
            }
        }
    }
    best.and_then(|(_, id64, _)| id64.checked_sub(STEAM_ID64_BASE))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_string(bytes: &mut Vec<u8>, value: &str) {
        bytes.extend(value.as_bytes());
        bytes.push(0);
    }

    fn field(kind: u8, key: &str, value: &[u8]) -> Vec<u8> {
        let mut out = vec![kind];
        write_string(&mut out, key);
        out.extend_from_slice(value);
        out
    }

    fn object(key: &str, body: &[u8]) -> Vec<u8> {
        let mut out = vec![TYPE_NONE];
        write_string(&mut out, key);
        out.extend_from_slice(body);
        out.push(TYPE_END);
        out
    }

    #[test]
    fn parsea_keyvalues_binario() {
        let mut bytes = Vec::new();
        let mut body = Vec::new();
        body.extend(field(TYPE_STRING, "type", b"ACHIEVEMENTS\0"));
        body.extend(field(TYPE_INT32, "count", &7i32.to_le_bytes()));
        body.extend(field(TYPE_UINT64, "big", &99u64.to_le_bytes()));
        let nested = object("bits", &field(TYPE_STRING, "name", b"Achievement_1\0"));
        body.extend(nested);
        bytes.extend(object("730", &object("stats", &body)));
        bytes.push(TYPE_END);

        let root = parse_binary(&bytes).expect("KV válido");
        let app = root.as_map().and_then(|m| get_map(m, "730")).expect("app");
        let stats = get_map(app, "stats").expect("stats");
        assert_eq!(get_str(stats, "type"), Some("ACHIEVEMENTS"));
        assert_eq!(get(stats, "count").and_then(Kv::as_u32), Some(7));
        assert_eq!(get(stats, "big").and_then(Kv::as_u64), Some(99));
        let bits = get_map(stats, "bits").expect("bits");
        assert_eq!(get_str(bits, "name"), Some("Achievement_1"));
    }

    #[test]
    fn lee_progreso_y_tiempos() {
        let mut body = Vec::new();
        body.extend(field(TYPE_INT32, "data", &0b101i32.to_le_bytes()));
        let times = object(
            "AchievementTimes",
            &field(TYPE_INT32, "0", &1_700_000_000i32.to_le_bytes()),
        );
        body.extend(times);
        let cache = object("cache", &object("2", &body));
        let root = parse_binary(&cache).expect("KV válido");

        let progress = read_progress(&root);
        let group = progress.get("2").expect("grupo");
        assert_eq!(group.data, 0b101);
        assert_eq!(group.times.get(&0), Some(&1_700_000_000));
    }

    #[test]
    fn localiza_textos_y_iconos() {
        let mut display = BTreeMap::new();
        let mut names = BTreeMap::new();
        names.insert("english".to_string(), Kv::Str("First One".to_string()));
        names.insert("spanish".to_string(), Kv::Str("El primero".to_string()));
        display.insert("name".to_string(), Kv::Map(names));
        let display = Kv::Map(display);
        let display = display.as_map().unwrap();
        assert_eq!(
            localized(Some(display), "name", Lang::Es).as_deref(),
            Some("El primero")
        );
        assert_eq!(
            localized(Some(display), "name", Lang::En).as_deref(),
            Some("First One")
        );
        assert_eq!(
            icon_url(49520, Some("abc.jpg")).as_deref(),
            Some("https://cdn.cloudflare.steamstatic.com/steamcommunity/public/images/apps/49520/abc.jpg")
        );
    }
}
