use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{Achievement, Achievements};
use crate::config::Lang;
use crate::model::Game;

#[derive(Clone)]
enum LocalIcon {
    Url(String),
    File(PathBuf),
}

struct Definition {
    id: String,
    title: String,
    description: String,
    hidden: bool,
    icon: Option<LocalIcon>,
    icon_gray: Option<LocalIcon>,
}

#[derive(Clone, Default)]
struct Progress {
    unlocked: bool,
    unlocked_at: Option<i64>,
}

#[derive(Default)]
struct ProgressMap(BTreeMap<String, (String, Progress)>);

impl ProgressMap {
    fn insert(&mut self, id: &str, progress: Progress) {
        self.0.insert(id.to_lowercase(), (id.to_string(), progress));
    }

    fn get(&self, id: &str) -> Option<&Progress> {
        self.0.get(&id.to_lowercase()).map(|(_, progress)| progress)
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn unlocked(&self) -> usize {
        self.0
            .values()
            .filter(|(_, progress)| progress.unlocked)
            .count()
    }

    fn fallback_definitions(&self) -> Vec<Definition> {
        self.0
            .values()
            .map(|(id, _)| Definition {
                id: id.clone(),
                title: id.clone(),
                description: String::new(),
                hidden: false,
                icon: None,
                icon_gray: None,
            })
            .collect()
    }
}

enum ProgressKind {
    Goldberg,
    Rune,
}

pub(super) fn for_game(game: &Game, lang: Lang) -> Option<Achievements> {
    let dirs = game_dirs(game);
    if let Some(path) = find_file(&dirs, "SOVEREIGN.ini", 4) {
        if let Some(found) = load_sovereign(&path, game.app_id, game.id.as_str(), lang) {
            return Some(found);
        }
    }

    let app_id = detect_app_id(game, &dirs)?;
    let settings = find_steam_settings(&dirs);
    let mut definitions = Vec::new();
    if let Some(settings) = settings.as_ref() {
        definitions = read_steam_settings(settings, lang);
    }

    let (files, rune_dirs) = progress_sources(game, app_id);
    if definitions.is_empty() {
        for dir in &rune_dirs {
            let aw = dir.join("aw-achievements.json");
            if let Some(text) = read_text(&aw) {
                definitions = parse_aw_schema(&text, lang, dir);
                if !definitions.is_empty() {
                    break;
                }
            }
        }
    }

    let progress = best_progress(&files);
    if definitions.is_empty() {
        if progress.is_empty() {
            return None;
        }
        definitions = progress.fallback_definitions();
    }

    Some(build(app_id, definitions, &progress))
}

fn load_sovereign(
    path: &Path,
    known_app_id: Option<u32>,
    fallback_id: &str,
    _lang: Lang,
) -> Option<Achievements> {
    let text = read_text(path)?;
    let dir = path.parent()?;
    let icon_dir = dir.join("achievements");
    let mut app_id = 0u32;
    let mut section = String::new();
    let mut pending: Option<(String, String)> = None;
    let mut definitions = Vec::new();
    let mut progress = ProgressMap::default();

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with(';') || line.starts_with('#') {
            if section.eq_ignore_ascii_case("achievements") {
                if let Some(meta) = parse_sovereign_comment(line) {
                    pending = Some(meta);
                }
            }
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_string();
            pending = None;
            continue;
        }
        if section.eq_ignore_ascii_case("game") {
            if let Some((key, value)) = line.split_once('=') {
                if key.trim().eq_ignore_ascii_case("AppID") {
                    app_id = value.trim().parse::<u32>().unwrap_or(app_id);
                }
            }
            continue;
        }
        if !section.eq_ignore_ascii_case("achievements") {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            pending = None;
            continue;
        };
        let id = key.trim();
        if id.is_empty() {
            pending = None;
            continue;
        }
        let (title, description) = pending.take().unwrap_or_else(|| (id.to_string(), String::new()));
        let state = parse_unlock_value(value.trim());
        progress.insert(
            id,
            Progress {
                unlocked: state.0,
                unlocked_at: state.1,
            },
        );
        let icon = find_sovereign_icon(&icon_dir, id).map(LocalIcon::File);
        definitions.push(Definition {
            id: id.to_string(),
            title,
            description,
            hidden: false,
            icon,
            icon_gray: None,
        });
    }

    if definitions.is_empty() {
        return None;
    }
    let app_id = if app_id > 0 {
        app_id
    } else {
        known_app_id.or_else(|| fallback_id.parse::<u32>().ok()).unwrap_or(0)
    };
    Some(build(app_id, definitions, &progress))
}

fn parse_sovereign_comment(line: &str) -> Option<(String, String)> {
    let rest = line.trim_start().strip_prefix(';')?.trim();
    let rest = rest.strip_prefix('[')?;
    let (_, after) = rest.split_once(']')?;
    let text = after.trim();
    if text.is_empty() {
        return None;
    }
    let (title, description) = match text.split_once(": ") {
        Some(pair) => pair,
        None => match text.split_once(':') {
            Some(pair) => pair,
            None => (text, ""),
        },
    };
    let title = title.trim();
    if title.is_empty() {
        return None;
    }
    Some((title.to_string(), description.trim().to_string()))
}

fn parse_unlock_value(value: &str) -> (bool, Option<i64>) {
    let value = value.trim().trim_matches('"');
    if value.is_empty()
        || value == "0"
        || value.eq_ignore_ascii_case("false")
        || value.eq_ignore_ascii_case("no")
    {
        return (false, None);
    }
    if let Ok(number) = value.parse::<u64>() {
        if number == 0 {
            return (false, None);
        }
        if number == 1 {
            return (true, None);
        }
        return (true, Some(number.min(i64::MAX as u64) as i64));
    }
    (true, None)
}

fn find_sovereign_icon(dir: &Path, id: &str) -> Option<PathBuf> {
    for ext in ["jpg", "jpeg", "png", "webp"] {
        let candidate = dir.join(format!("{id}.{ext}"));
        if candidate.is_file() {
            return Some(candidate);
        }
        let upper = dir.join(format!("{id}.{}", ext.to_uppercase()));
        if upper.is_file() {
            return Some(upper);
        }
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        let Some(ext) = path.extension().and_then(|ext| ext.to_str()) else {
            continue;
        };
        if stem.eq_ignore_ascii_case(id)
            && matches!(ext.to_lowercase().as_str(), "jpg" | "jpeg" | "png" | "webp")
        {
            return Some(path);
        }
    }
    None
}

fn game_dirs(game: &Game) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut push = |path: PathBuf| {
        if !path.is_dir() {
            return;
        }
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        if !dirs.contains(&path) {
            dirs.push(path);
        }
    };
    push(game.install_dir.clone());
    if let Some(executable) = game.executable.as_ref() {
        if let Some(parent) = executable.parent() {
            push(parent.to_path_buf());
        }
    }
    dirs
}

fn find_file(roots: &[PathBuf], name: &str, max_depth: usize) -> Option<PathBuf> {
    let mut queue: VecDeque<(PathBuf, usize)> = roots.iter().cloned().map(|p| (p, 0)).collect();
    let mut visited = 0usize;
    while let Some((dir, depth)) = queue.pop_front() {
        let direct = dir.join(name);
        if direct.is_file() {
            return Some(direct);
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_file()
                && entry
                    .file_name()
                    .to_string_lossy()
                    .eq_ignore_ascii_case(name)
            {
                return Some(entry.path());
            }
            if kind.is_dir() && !kind.is_symlink() && depth < max_depth {
                visited += 1;
                if visited > 2000 {
                    return None;
                }
                queue.push_back((entry.path(), depth + 1));
            }
        }
    }
    None
}

fn find_steam_settings(roots: &[PathBuf]) -> Option<PathBuf> {
    let mut queue: VecDeque<(PathBuf, usize)> = roots.iter().cloned().map(|p| (p, 0)).collect();
    let mut visited = 0usize;
    while let Some((dir, depth)) = queue.pop_front() {
        if let Some(settings) = child_dir_ci(&dir, "steam_settings") {
            if settings.join("achievements.json").is_file()
                || settings.join("aw-achievements.json").is_file()
            {
                return Some(settings);
            }
        }
        if depth >= 5 {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() && !kind.is_symlink() {
                visited += 1;
                if visited > 1500 {
                    return None;
                }
                queue.push_back((entry.path(), depth + 1));
            }
        }
    }
    None
}

fn child_dir_ci(parent: &Path, name: &str) -> Option<PathBuf> {
    let exact = parent.join(name);
    if exact.is_dir() {
        return Some(exact);
    }
    let entries = std::fs::read_dir(parent).ok()?;
    for entry in entries.flatten() {
        if entry.file_type().ok()?.is_dir()
            && entry.file_name().to_string_lossy().eq_ignore_ascii_case(name)
        {
            return Some(entry.path());
        }
    }
    None
}

fn read_steam_settings(settings: &Path, lang: Lang) -> Vec<Definition> {
    let schema = settings.join("achievements.json");
    if let Some(text) = read_text(&schema) {
        let definitions = parse_goldberg_schema(&text, lang, settings);
        if !definitions.is_empty() {
            return definitions;
        }
    }
    let aw = settings.join("aw-achievements.json");
    if let Some(text) = read_text(&aw) {
        return parse_aw_schema(&text, lang, settings);
    }
    Vec::new()
}

fn detect_app_id(game: &Game, dirs: &[PathBuf]) -> Option<u32> {
    if let Some(app_id) = game.app_id.filter(|app_id| *app_id > 0) {
        return Some(app_id);
    }
    if let Some(path) = find_file(dirs, "SOVEREIGN.ini", 4) {
        if let Some(text) = read_text(&path) {
            if let Some(app_id) = parse_sovereign_app_id(&text) {
                return Some(app_id);
            }
        }
    }
    if let Some(path) = find_file(dirs, "steam_emu.ini", 4) {
        if let Some(text) = read_text(&path) {
            if let Some(app_id) = parse_steam_emu_app_id(&text) {
                return Some(app_id);
            }
        }
    }
    if let Some(path) = find_file(dirs, "steam_appid.txt", 4) {
        if let Some(text) = read_text(&path) {
            if let Some(app_id) = text
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .and_then(|line| line.parse::<u32>().ok())
            {
                return Some(app_id);
            }
        }
    }
    None
}

fn parse_sovereign_app_id(text: &str) -> Option<u32> {
    let mut section = String::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_string();
            continue;
        }
        if !section.eq_ignore_ascii_case("game") {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            if key.trim().eq_ignore_ascii_case("AppID") {
                return value.trim().parse::<u32>().ok();
            }
        }
    }
    None
}

fn parse_steam_emu_app_id(text: &str) -> Option<u32> {
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') || line.starts_with('[')
        {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            if key.trim().eq_ignore_ascii_case("AppId") {
                return value.trim().parse::<u32>().ok();
            }
        }
    }
    None
}

fn parse_goldberg_schema(text: &str, lang: Lang, base: &Path) -> Vec<Definition> {
    let Ok(root) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let Some(items) = root.as_array() else {
        return Vec::new();
    };
    parse_schema_list(items, lang, base)
}

fn parse_aw_schema(text: &str, lang: Lang, base: &Path) -> Vec<Definition> {
    let Ok(root) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    if let Some(items) = root.as_array() {
        return parse_schema_list(items, lang, base);
    }
    let Some(items) = root
        .get("achievement")
        .and_then(|achievement| achievement.get("list"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    parse_schema_list(items, lang, base)
}

fn parse_schema_list(items: &[Value], lang: Lang, base: &Path) -> Vec<Definition> {
    let mut definitions = Vec::new();
    for item in items {
        let Some(object) = item.as_object() else {
            continue;
        };
        let Some(id) = string_field(object, "name") else {
            continue;
        };
        let title = localized_json(object.get("displayName"), lang).unwrap_or_else(|| id.clone());
        let description = localized_json(object.get("description"), lang).unwrap_or_default();
        let hidden = object
            .get("hidden")
            .map(json_truthy)
            .unwrap_or(false);
        let icon = string_field(object, "icon")
            .and_then(|raw| resolve_icon_ref(base, &raw));
        let icon_gray = string_field(object, "icongray")
            .or_else(|| string_field(object, "icon_gray"))
            .and_then(|raw| resolve_icon_ref(base, &raw));
        definitions.push(Definition {
            id,
            title,
            description,
            hidden,
            icon,
            icon_gray,
        });
    }
    definitions
}

fn string_field(object: &serde_json::Map<String, Value>, key: &str) -> Option<String> {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn localized_json(value: Option<&Value>, lang: Lang) -> Option<String> {
    let value = value?;
    if let Some(text) = value.as_str() {
        let text = text.trim();
        return (!text.is_empty()).then(|| text.to_string());
    }
    let map = value.as_object()?;
    let preferred: &[&str] = match lang {
        Lang::Es => &["spanish", "es"],
        Lang::En => &["english", "en"],
    };
    for key in preferred {
        if let Some(text) = map
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(key))
            .and_then(|(_, value)| value.as_str())
            .map(str::trim)
            .filter(|text| !text.is_empty())
        {
            return Some(text.to_string());
        }
    }
    for key in ["english", "en"] {
        if let Some(text) = map
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(key))
            .and_then(|(_, value)| value.as_str())
            .map(str::trim)
            .filter(|text| !text.is_empty())
        {
            return Some(text.to_string());
        }
    }
    map.values()
        .filter_map(Value::as_str)
        .map(str::trim)
        .find(|text| !text.is_empty())
        .map(str::to_string)
}

fn json_truthy(value: &Value) -> bool {
    match value {
        Value::Bool(value) => *value,
        Value::Number(number) => number
            .as_i64()
            .map(|value| value != 0)
            .or_else(|| number.as_u64().map(|value| value != 0))
            .or_else(|| number.as_f64().map(|value| value != 0.0))
            .unwrap_or(false),
        Value::String(text) => {
            let text = text.trim();
            text == "1"
                || text.eq_ignore_ascii_case("true")
                || text.eq_ignore_ascii_case("yes")
        }
        _ => false,
    }
}

fn json_timestamp(value: &Value) -> Option<i64> {
    let timestamp = match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_u64().map(|value| value.min(i64::MAX as u64) as i64)),
        Value::String(text) => text.trim().parse::<i64>().ok(),
        _ => None,
    }?;
    (timestamp > 1).then_some(timestamp)
}

fn resolve_icon_ref(base: &Path, raw: &str) -> Option<LocalIcon> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if raw.starts_with("http://") || raw.starts_with("https://") {
        return Some(LocalIcon::Url(raw.to_string()));
    }
    let root = std::fs::canonicalize(base).ok()?;
    let clean = raw.replace('\\', "/");
    let mut candidates = vec![base.join(&clean)];
    let in_images = base.join("achievement_images").join(&clean);
    if !candidates.contains(&in_images) {
        candidates.push(in_images);
    }
    for candidate in candidates {
        let Ok(path) = std::fs::canonicalize(&candidate) else {
            continue;
        };
        if path.is_file() && path.starts_with(&root) {
            return Some(LocalIcon::File(path));
        }
    }
    None
}

fn progress_sources(game: &Game, app_id: u32) -> (Vec<(PathBuf, ProgressKind)>, Vec<PathBuf>) {
    let mut files = Vec::new();
    let mut rune_dirs = Vec::new();
    let mut add_file = |path: PathBuf, kind: ProgressKind| {
        if !files.iter().any(|(seen, _)| seen == &path) {
            files.push((path, kind));
        }
    };

    let app = app_id.to_string();
    for base in native_save_bases() {
        for folder in ["GSE Saves", "Goldberg SteamEmu Saves"] {
            add_file(
                base.join(folder).join(&app).join("achievements.json"),
                ProgressKind::Goldberg,
            );
        }
    }

    for prefix in prefixes(game, app_id) {
        let drive = prefix.join("drive_c");
        let users = resolve_ci(&drive, &["users"]);
        if let Some(users) = users {
            if let Ok(entries) = std::fs::read_dir(users) {
                for entry in entries.flatten() {
                    if !entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                        continue;
                    }
                    let Some(appdata) = resolve_ci(&entry.path(), &["AppData", "Roaming"]) else {
                        continue;
                    };
                    for folder in ["GSE Saves", "Goldberg SteamEmu Saves"] {
                        add_file(
                            appdata.join(folder).join(&app).join("achievements.json"),
                            ProgressKind::Goldberg,
                        );
                    }
                }
            }
        }
        if let Some(docs) = resolve_ci(&drive, &["users", "Public", "Documents"]) {
            for emulator in ["RUNE", "CODEX"] {
                let dir = docs.join("Steam").join(emulator).join(&app);
                add_file(dir.join("achievements.ini"), ProgressKind::Rune);
                if !rune_dirs.contains(&dir) {
                    rune_dirs.push(dir);
                }
            }
        }
    }

    (files, rune_dirs)
}

fn native_save_bases() -> Vec<PathBuf> {
    let mut bases = Vec::new();
    let mut push = |path: PathBuf| {
        if !bases.contains(&path) {
            bases.push(path);
        }
    };
    #[cfg(windows)]
    if let Ok(appdata) = std::env::var("APPDATA") {
        push(PathBuf::from(appdata));
    }
    #[cfg(not(windows))]
    {
        if let Some(data) = dirs::data_dir() {
            push(data);
        }
        if let Some(home) = dirs::home_dir() {
            push(home.join(".local/share"));
        }
    }
    bases
}

fn prefixes(game: &Game, app_id: u32) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut push = |path: PathBuf| {
        if !path.is_dir() {
            return;
        }
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        if !out.contains(&path) {
            out.push(path);
        }
    };
    if let Some(prefix) = game.prefix.as_ref() {
        push(crate::prefix::expand(&prefix.to_string_lossy()));
    }
    for root in crate::scan::steam_roots() {
        push(
            root.join("steamapps")
                .join("compatdata")
                .join(app_id.to_string())
                .join("pfx"),
        );
    }
    if let Some((prefix, _)) = crate::prefix::detect_for_with_root(game, None) {
        push(prefix);
    }
    out
}

fn resolve_ci(base: &Path, parts: &[&str]) -> Option<PathBuf> {
    let mut current = base.to_path_buf();
    for part in parts {
        let exact = current.join(part);
        if exact.exists() {
            current = exact;
            continue;
        }
        let entries = std::fs::read_dir(&current).ok()?;
        let mut found = None;
        for entry in entries.flatten() {
            if entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(part)
            {
                found = Some(entry.path());
                break;
            }
        }
        current = found?;
    }
    Some(current)
}

fn best_progress(files: &[(PathBuf, ProgressKind)]) -> ProgressMap {
    let mut best: Option<(usize, usize, u64, ProgressMap)> = None;
    for (path, kind) in files {
        if !path.is_file() {
            continue;
        }
        let Some(text) = read_text(path) else {
            continue;
        };
        let progress = match kind {
            ProgressKind::Goldberg => parse_goldberg_progress(&text),
            ProgressKind::Rune => parse_rune_progress(&text),
        };
        if progress.is_empty() {
            continue;
        }
        let unlocked = progress.unlocked();
        let len = progress.0.len();
        let modified = std::fs::metadata(path)
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        let better = best
            .as_ref()
            .map(|(best_unlocked, best_len, best_modified, _)| {
                (unlocked, len, modified) > (*best_unlocked, *best_len, *best_modified)
            })
            .unwrap_or(true);
        if better {
            best = Some((unlocked, len, modified, progress));
        }
    }
    best.map(|(_, _, _, progress)| progress)
        .unwrap_or_default()
}

fn parse_goldberg_progress(text: &str) -> ProgressMap {
    let mut progress = ProgressMap::default();
    let Ok(Value::Object(root)) = serde_json::from_str::<Value>(text) else {
        return progress;
    };
    for (id, value) in root {
        let Some(object) = value.as_object() else {
            continue;
        };
        let earned = object
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case("earned"))
            .map(|(_, value)| json_truthy(value));
        let mut unlocked_at = None;
        for key in [
            "earned_time",
            "earnedTime",
            "unlock_time",
            "unlockTime",
            "UnlockTime",
        ] {
            if let Some(value) = object
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(key))
                .map(|(_, value)| value)
            {
                unlocked_at = json_timestamp(value);
                if unlocked_at.is_some() {
                    break;
                }
            }
        }
        let unlocked = earned.unwrap_or(unlocked_at.is_some());
        progress.insert(
            &id,
            Progress {
                unlocked,
                unlocked_at: unlocked.then_some(unlocked_at).flatten(),
            },
        );
    }
    progress
}

fn parse_rune_progress(text: &str) -> ProgressMap {
    struct Section {
        name: String,
        achieved: bool,
        unlocked_at: Option<i64>,
        recognized: bool,
    }
    let mut progress = ProgressMap::default();
    let mut current: Option<Section> = None;
    let flush = |section: Option<Section>, progress: &mut ProgressMap| {
        if let Some(section) = section {
            if section.recognized {
                progress.insert(
                    &section.name,
                    Progress {
                        unlocked: section.achieved,
                        unlocked_at: section.achieved.then_some(section.unlocked_at).flatten(),
                    },
                );
            }
        }
    };
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            flush(current.take(), &mut progress);
            let name = line[1..line.len() - 1].trim();
            current = if name.is_empty() || name.eq_ignore_ascii_case("Settings") {
                None
            } else {
                Some(Section {
                    name: name.to_string(),
                    achieved: false,
                    unlocked_at: None,
                    recognized: false,
                })
            };
            continue;
        }
        let Some(section) = current.as_mut() else {
            continue;
        };
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.eq_ignore_ascii_case("Achieved") {
            section.achieved = parse_unlock_value(value).0;
            section.recognized = true;
        } else if key.eq_ignore_ascii_case("UnlockTime") {
            section.unlocked_at = json_timestamp(&Value::String(value.trim().to_string()));
            section.recognized = true;
        } else if key.eq_ignore_ascii_case("CurProgress")
            || key.eq_ignore_ascii_case("MaxProgress")
        {
            section.recognized = true;
        }
    }
    flush(current.take(), &mut progress);
    progress
}

fn build(app_id: u32, definitions: Vec<Definition>, progress: &ProgressMap) -> Achievements {
    let mut items: Vec<Achievement> = definitions
        .into_iter()
        .map(|definition| {
            let state = progress.get(&definition.id);
            let unlocked = state.map(|state| state.unlocked).unwrap_or(false);
            let icon = definition
                .icon
                .as_ref()
                .and_then(|icon| expose_icon(app_id, &definition.id, icon, ""));
            let icon_gray = definition
                .icon_gray
                .as_ref()
                .and_then(|icon| expose_icon(app_id, &definition.id, icon, "_gray"));
            let icon_path = icon
                .as_ref()
                .and_then(|(_, path)| path.clone())
                .or_else(|| icon_gray.as_ref().and_then(|(_, path)| path.clone()));
            Achievement {
                id: definition.id.clone(),
                title: definition.title,
                description: definition.description,
                hidden: definition.hidden,
                unlocked,
                unlocked_at: state.and_then(|state| state.unlocked_at),
                icon: icon.map(|(url, _)| url),
                icon_gray: icon_gray.map(|(url, _)| url),
                icon_path,
            }
        })
        .collect();
    items.sort_by_cached_key(|item| item.title.to_lowercase());
    let unlocked = items.iter().filter(|item| item.unlocked).count();
    Achievements {
        app_id,
        total: items.len(),
        unlocked,
        items,
    }
}

fn expose_icon(
    app_id: u32,
    id: &str,
    icon: &LocalIcon,
    suffix: &str,
) -> Option<(String, Option<PathBuf>)> {
    match icon {
        LocalIcon::Url(url) => Some((url.clone(), None)),
        LocalIcon::File(path) => cache_icon(app_id, id, suffix, path)
            .map(|url| (url, Some(icon_cache_path(app_id, id, suffix, path)))),
    }
}

fn icon_cache_path(app_id: u32, id: &str, suffix: &str, source: &Path) -> PathBuf {
    let mut safe: String = id
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if safe.is_empty() || safe == "." || safe == ".." {
        safe = "icon".to_string();
    }
    let ext = source
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_lowercase)
        .filter(|ext| matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "ico"))
        .unwrap_or_else(|| "jpg".to_string());
    icon_cache_root()
        .join("achievement-icons")
        .join(app_id.to_string())
        .join(format!("{safe}{suffix}.{ext}"))
}

fn cache_icon(app_id: u32, id: &str, suffix: &str, source: &Path) -> Option<String> {
    if !source.is_file() {
        return None;
    }
    let target = icon_cache_path(app_id, id, suffix, source);
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir).ok()?;
    }
    let needs_copy = match (std::fs::metadata(source), std::fs::metadata(&target)) {
        (Ok(source_meta), Ok(target_meta)) => source_meta.len() != target_meta.len(),
        _ => true,
    };
    if needs_copy {
        std::fs::copy(source, &target).ok()?;
    }
    Some(crate::media::url(&target, 0))
}

fn icon_cache_root() -> PathBuf {
    #[cfg(test)]
    {
        std::env::temp_dir().join(format!("auera-test-icons-{}", std::process::id()))
    }
    #[cfg(not(test))]
    {
        crate::config::data_dir()
    }
}

fn read_text(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_sovereign_con_iconos_y_estado() {
        let dir = std::env::temp_dir().join(format!("auera-sovereign-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("achievements")).unwrap();
        std::fs::write(dir.join("achievements/ACH_ONE.jpg"), b"uno").unwrap();
        std::fs::write(dir.join("achievements/ACH_TWO.png"), b"dos").unwrap();
        let ini = "[Game]\nAppID=307690\n\n[Achievements]\n\
; [normal] Primero: Primer logro.\nACH_ONE=1700000000\n\
; [rare] Segundo: Segundo logro.\nACH_TWO=0\n";
        std::fs::write(dir.join("SOVEREIGN.ini"), ini).unwrap();

        let items = load_sovereign(
            &dir.join("SOVEREIGN.ini"),
            None,
            "hydra:steam:307690",
            Lang::Es,
        )
        .expect("logros");
        assert_eq!(items.app_id, 307690);
        assert_eq!(items.total, 2);
        assert_eq!(items.unlocked, 1);
        let first = items.items.iter().find(|item| item.id == "ACH_ONE").unwrap();
        assert_eq!(first.title, "Primero");
        assert_eq!(first.description, "Primer logro.");
        assert!(first.unlocked);
        assert_eq!(first.unlocked_at, Some(1_700_000_000));
        assert!(first.icon.is_some());
        let second = items.items.iter().find(|item| item.id == "ACH_TWO").unwrap();
        assert!(!second.unlocked);
        assert_eq!(second.unlocked_at, None);
        assert!(second.icon.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parsea_schema_goldberg_localizado() {
        let schema = r#"[
          {
            "name": "ACH_WIN",
            "displayName": {"english": "First Win", "spanish": "Primera victoria"},
            "description": "Win a game.",
            "hidden": "0",
            "icon": "images/win.jpg",
            "icongray": "images/win_gray.jpg"
          },
          {
            "name": "ACH_SECRET",
            "displayName": "Secret",
            "description": "",
            "hidden": "1",
            "icon_gray": "images/secret.png"
          }
        ]"#;
        let definitions = parse_goldberg_schema(schema, Lang::Es, Path::new("/tmp"));
        assert_eq!(definitions.len(), 2);
        assert_eq!(definitions[0].title, "Primera victoria");
        assert!(!definitions[0].hidden);
        assert_eq!(definitions[1].id, "ACH_SECRET");
        assert!(definitions[1].hidden);
    }

    #[test]
    fn parsea_guardado_goldberg() {
        let save = r#"{
          "ACH_ONE": {"earned": true, "earned_time": 1710000000},
          "ACH_TWO": {"earned": 0, "earned_time": 0},
          "ACH_THREE": {"earned": "1"}
        }"#;
        let progress = parse_goldberg_progress(save);
        assert_eq!(progress.unlocked(), 2);
        assert_eq!(
            progress.get("ach_one").and_then(|p| p.unlocked_at),
            Some(1_710_000_000)
        );
        assert!(progress.get("ACH_THREE").unwrap().unlocked);
        assert!(!progress.get("ACH_TWO").unwrap().unlocked);
    }

    #[test]
    fn parsea_guardado_rune() {
        let save = "[ACH_ONE]\nAchieved=1\nCurProgress=0\nMaxProgress=0\n\
UnlockTime=1780259580\n\n[ACH_TWO]\nAchieved=0\nUnlockTime=0\n";
        let progress = parse_rune_progress(save);
        assert_eq!(progress.unlocked(), 1);
        assert_eq!(
            progress.get("ACH_ONE").and_then(|p| p.unlocked_at),
            Some(1_780_259_580)
        );
        assert!(!progress.get("ACH_TWO").unwrap().unlocked);
    }
}
