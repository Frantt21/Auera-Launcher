use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use super::MinecraftSettings;
use crate::config;

const SKIN_PACK_DIR: &str = "auera-skin";
const SKIN_PACK_ENTRY: &str = "file/auera-skin";
const MAX_ICON_BYTES: u64 = 8 * 1024 * 1024;
const MAX_ICON_SIDE: u32 = 256;
const CACHE_VERSION: u32 = 1;

const SKIN_TEXTURES: &[&str] = &[
    "assets/minecraft/textures/entity/steve.png",
    "assets/minecraft/textures/entity/alex.png",
    "assets/minecraft/textures/entity/player/steve.png",
    "assets/minecraft/textures/entity/player/alex.png",
    "assets/minecraft/textures/entity/player/wide/steve.png",
    "assets/minecraft/textures/entity/player/wide/alex.png",
    "assets/minecraft/textures/entity/player/wide/ari.png",
    "assets/minecraft/textures/entity/player/wide/efe.png",
    "assets/minecraft/textures/entity/player/wide/kai.png",
    "assets/minecraft/textures/entity/player/wide/makena.png",
    "assets/minecraft/textures/entity/player/wide/noor.png",
    "assets/minecraft/textures/entity/player/wide/sunny.png",
    "assets/minecraft/textures/entity/player/wide/zuri.png",
    "assets/minecraft/textures/entity/player/slim/alex.png",
    "assets/minecraft/textures/entity/player/slim/ari.png",
    "assets/minecraft/textures/entity/player/slim/efe.png",
    "assets/minecraft/textures/entity/player/slim/kai.png",
    "assets/minecraft/textures/entity/player/slim/makena.png",
    "assets/minecraft/textures/entity/player/slim/noor.png",
    "assets/minecraft/textures/entity/player/slim/steve.png",
    "assets/minecraft/textures/entity/player/slim/sunny.png",
    "assets/minecraft/textures/entity/player/slim/zuri.png",
];

#[derive(Debug, Clone, Serialize)]
pub struct SkinEntry {
    pub file: String,
    pub name: String,
    pub path: String,
    pub size: u64,
    pub modified: u64,
    pub active: bool,
    pub accent: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContentItem {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub path: String,
    pub size: u64,
    pub modified: u64,
    pub cover: Option<String>,
}

pub fn skins_dir() -> PathBuf {
    config::data_dir().join("minecraft").join("skins")
}

pub fn cache_dir() -> PathBuf {
    config::data_dir().join("minecraft-content")
}

pub fn skins() -> Vec<SkinEntry> {
    let dir = skins_dir();
    let settings = MinecraftSettings::load();
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut list = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || path.extension().and_then(|ext| ext.to_str()) != Some("png") {
            continue;
        }
        let Some(file) = path.file_name().and_then(|name| name.to_str()).map(str::to_string) else {
            continue;
        };
        let Some(meta) = fs::metadata(&path).ok() else {
            continue;
        };
        let accent = crate::accent::analyze(&path)
            .map(|color| color.to_hex())
            .unwrap_or_else(|| "#e6e6ec".into());
        list.push(SkinEntry {
            name: path
                .file_stem()
                .and_then(|name| name.to_str())
                .unwrap_or(&file)
                .to_string(),
            active: settings.skin.as_deref() == Some(file.as_str()),
            path: path.to_string_lossy().to_string(),
            file,
            size: meta.len(),
            modified: modified_secs(&meta),
            accent,
        });
    }
    list.sort_by(|a, b| {
        b.active
            .cmp(&a.active)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    list
}

pub fn import_skin(source: &str) -> Result<String, String> {
    let source = PathBuf::from(source);
    if !source.is_file() {
        return Err("El archivo de skin no existe".into());
    }
    let bytes = fs::read(&source).map_err(|error| format!("No se pudo leer la skin: {error}"))?;
    let image = image::load_from_memory(&bytes)
        .map_err(|error| format!("La skin no es un PNG válido: {error}"))?;
    let (width, height) = (image.width(), image.height());
    if !(width == 64 && (height == 64 || height == 32)) {
        return Err("La skin debe ser un PNG de 64×64 (o 64×32 para versiones antiguas)".into());
    }

    let dir = skins_dir();
    fs::create_dir_all(&dir).map_err(|error| format!("No se pudo crear la carpeta de skins: {error}"))?;
    let stem = source
        .file_stem()
        .and_then(|name| name.to_str())
        .map(sanitize_stem)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "skin".into());

    let mut file_name = format!("{stem}.png");
    let mut suffix = 2;
    loop {
        let target = dir.join(&file_name);
        if !target.is_file() {
            fs::write(&target, &bytes)
                .map_err(|error| format!("No se pudo guardar la skin: {error}"))?;
            break;
        }
        if fs::read(&target).ok().as_deref() == Some(bytes.as_slice()) {
            break;
        }
        file_name = format!("{stem}-{suffix}.png");
        suffix += 1;
        if suffix > 9999 {
            return Err("No se pudo encontrar un nombre para la skin".into());
        }
    }

    let mut settings = MinecraftSettings::load();
    settings.skin = Some(file_name.clone());
    settings.save();
    Ok(file_name)
}

pub fn set_skin(file: Option<String>) -> Result<(), String> {
    let mut settings = MinecraftSettings::load();
    settings.skin = match file {
        Some(name) => {
            let path = skin_path(&name)?;
            if !path.is_file() {
                return Err("La skin seleccionada no existe".into());
            }
            Some(name)
        }
        None => None,
    };
    settings.save();
    Ok(())
}

pub fn export_skin(file: &str, destination: &str) -> Result<String, String> {
    if destination.trim().is_empty() {
        return Err("Indica dónde guardar la skin".into());
    }
    let source = skin_path(file)?;
    if !source.is_file() {
        return Err("La skin no existe".into());
    }
    let mut target = PathBuf::from(destination);
    if target.extension().is_none() {
        target.set_extension("png");
    }
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("No se pudo crear la carpeta de destino: {error}"))?;
        }
    }
    fs::copy(&source, &target).map_err(|error| format!("No se pudo exportar la skin: {error}"))?;
    Ok(target.to_string_lossy().to_string())
}

pub fn remove_skin(file: &str) -> Result<(), String> {
    let path = skin_path(file)?;
    if path.is_file() {
        fs::remove_file(&path).map_err(|error| format!("No se pudo eliminar la skin: {error}"))?;
    }
    let mut settings = MinecraftSettings::load();
    if settings.skin.as_deref() == Some(file) {
        settings.skin = None;
        settings.save();
    }
    Ok(())
}

fn skin_path(file: &str) -> Result<PathBuf, String> {
    if file.is_empty()
        || file.contains(['/', '\\'])
        || file == "."
        || file == ".."
        || Path::new(file).components().count() != 1
    {
        return Err("Nombre de skin no válido".into());
    }
    Ok(skins_dir().join(file))
}

fn sanitize_stem(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    cleaned.trim().trim_matches('.').chars().take(64).collect()
}

pub fn sync_skin(
    root: &Path,
    base_version: &str,
    client_jar: &Path,
    settings: &MinecraftSettings,
) -> Result<(), String> {
    let Some(file) = settings.skin.as_deref() else {
        disable_skin_pack(root);
        return Ok(());
    };
    let source = skin_path(file)?;
    if !source.is_file() {
        return Err(format!("La skin seleccionada no existe: {file}"));
    }
    let bytes = fs::read(&source).map_err(|error| format!("No se pudo leer la skin: {error}"))?;
    let format = resource_pack_format(base_version, client_jar);
    let pack_dir = root.join("resourcepacks").join(SKIN_PACK_DIR);
    if pack_dir.exists() {
        fs::remove_dir_all(&pack_dir)
            .map_err(|error| format!("No se pudo actualizar el pack de skin: {error}"))?;
    }
    for relative in SKIN_TEXTURES {
        let target = pack_dir.join(relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("No se pudo crear el pack de skin: {error}"))?;
        }
        fs::write(&target, &bytes)
            .map_err(|error| format!("No se pudo escribir el pack de skin: {error}"))?;
    }
    let meta = pack_metadata(format);
    fs::write(
        pack_dir.join("pack.mcmeta"),
        serde_json::to_vec_pretty(&meta).map_err(|error| error.to_string())?,
    )
    .map_err(|error| format!("No se pudo escribir pack.mcmeta: {error}"))?;
    enable_skin_pack(root)
}

fn pack_metadata(format: u32) -> serde_json::Value {
    let mut pack = serde_json::Map::new();
    pack.insert("description".into(), serde_json::json!("Auera Skin"));
    pack.insert("pack_format".into(), serde_json::json!(format));
    if format > 64 {
        // 1.21.9+ rejects old `supported_formats` together with the new
        // min/max range, which made the pack invisible to the game.
        pack.insert("min_format".into(), serde_json::json!(format));
        pack.insert("max_format".into(), serde_json::json!(999));
    }
    serde_json::json!({ "pack": pack })
}

fn disable_skin_pack(root: &Path) {
    let pack_dir = root.join("resourcepacks").join(SKIN_PACK_DIR);
    let options = root.join("options.txt");
    let has_entry = fs::read_to_string(&options)
        .map(|raw| raw.contains(SKIN_PACK_ENTRY))
        .unwrap_or(false);
    if !pack_dir.exists() && !has_entry {
        return;
    }
    if pack_dir.exists() {
        let _ = fs::remove_dir_all(&pack_dir);
    }
    let _ = update_options_pack(root, false);
}

fn enable_skin_pack(root: &Path) -> Result<(), String> {
    update_options_pack(root, true)
}

fn resource_pack_format(base_version: &str, client_jar: &Path) -> u32 {
    if let Some(format) = format_from_jar(client_jar) {
        return format;
    }
    fallback_pack_format(base_version)
}

fn format_from_jar(client_jar: &Path) -> Option<u32> {
    let file = File::open(client_jar).ok()?;
    let mut archive = ZipArchive::new(file).ok()?;
    let mut entry = archive.by_name("version.json").ok()?;
    let mut raw = String::new();
    entry.read_to_string(&mut raw).ok()?;
    let value: serde_json::Value = serde_json::from_str(&raw).ok()?;
    value
        .get("pack_version")?
        .get("resource_major")?
        .as_u64()
        .map(|number| number as u32)
}

fn fallback_pack_format(version: &str) -> u32 {
    let numbers: Vec<u32> = version
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .find_map(|part| {
            let parts: Vec<u32> = part
                .split('.')
                .filter(|piece| !piece.is_empty())
                .map(|piece| piece.parse().ok())
                .collect::<Option<Vec<_>>>()?;
            (!parts.is_empty()).then_some(parts)
        })
        .unwrap_or_default();
    let major = numbers.first().copied().unwrap_or(1);
    let minor = numbers.get(1).copied().unwrap_or(0);
    let patch = numbers.get(2).copied().unwrap_or(0);
    match major {
        1 => match minor {
            0..=8 => 1,
            9 | 10 => 2,
            11 | 12 => 3,
            13 | 14 => 4,
            15 => 5,
            16 => if patch >= 2 { 6 } else { 5 },
            17 => 7,
            18 => if patch >= 2 { 9 } else { 8 },
            19 => if patch >= 4 { 13 } else if patch == 3 { 12 } else { 9 },
            20 => match patch {
                0 | 1 => 15,
                2 => 18,
                3 | 4 => 22,
                5 | 6 => 32,
                _ => 34,
            },
            21 => match patch {
                0 | 1 => 34,
                2 | 3 => 42,
                4 => 46,
                5 => 55,
                6 => 63,
                7 | 8 => 64,
                _ => 64,
            },
            _ => 64,
        },
        _ if major >= 2 => 99,
        _ => 1,
    }
}

fn update_options_pack(root: &Path, enabled: bool) -> Result<(), String> {
    let path = root.join("options.txt");
    let exists = path.is_file();
    let original = if exists {
        fs::read_to_string(&path).map_err(|error| format!("No se pudo leer options.txt: {error}"))?
    } else if enabled {
        String::new()
    } else {
        return Ok(());
    };
    let mut lines: Vec<String> = original.lines().map(str::to_string).collect();
    let mut has_resource_packs = false;

    for line in &mut lines {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if key == "resourcePacks" {
            has_resource_packs = true;
            if let Some(next) = edit_list(value, SKIN_PACK_ENTRY, enabled) {
                *line = format!("resourcePacks:{next}");
            }
        } else if key == "incompatibleResourcePacks" {
            if let Some(next) = edit_list(value, SKIN_PACK_ENTRY, false) {
                *line = format!("incompatibleResourcePacks:{next}");
            }
        }
    }
    if enabled && !has_resource_packs {
        let entries = serde_json::to_string(&vec!["vanilla", SKIN_PACK_ENTRY])
            .map_err(|error| error.to_string())?;
        lines.push(format!("resourcePacks:{entries}"));
    }

    let mut next = lines.join("\n");
    if !next.is_empty() {
        next.push('\n');
    }
    if next != original {
        fs::write(&path, next).map_err(|error| format!("No se pudo escribir options.txt: {error}"))?;
    }
    Ok(())
}

fn edit_list(raw: &str, entry: &str, add: bool) -> Option<String> {
    let mut list: Vec<String> = serde_json::from_str(raw).ok()?;
    list.retain(|item| item != entry);
    if add {
        list.push(entry.to_string());
    }
    serde_json::to_string(&list).ok()
}

#[derive(Debug, Serialize, Deserialize)]
struct ContentCache {
    version: u32,
    root: String,
    kind: String,
    items: Vec<ContentItem>,
}

pub fn content_items(root: &Path, kind: &str, refresh: bool) -> Result<Vec<ContentItem>, String> {
    let root_text = root.to_string_lossy().into_owned();
    let index = cache_dir().join(format!("index-{}.json", cache_hash(&[&root_text, kind])));
    if !refresh {
        if let Ok(raw) = fs::read(&index) {
            if let Ok(cache) = serde_json::from_slice::<ContentCache>(&raw) {
                if cache.version == CACHE_VERSION && cache.root == root_text && cache.kind == kind {
                    return Ok(cache.items);
                }
            }
        }
    }
    let items = list_content(root, kind)?;
    if fs::create_dir_all(cache_dir()).is_ok() {
        let cache = ContentCache {
            version: CACHE_VERSION,
            root: root_text,
            kind: kind.to_string(),
            items: items.clone(),
        };
        if let Ok(raw) = serde_json::to_vec(&cache) {
            let _ = fs::write(&index, raw);
        }
    }
    Ok(items)
}

fn cache_hash(parts: &[&str]) -> String {
    let mut hasher = Md5::new();
    for (index, part) in parts.iter().enumerate() {
        if index > 0 {
            hasher.update(b"|");
        }
        hasher.update(part.as_bytes());
    }
    hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn list_content(root: &Path, kind: &str) -> Result<Vec<ContentItem>, String> {
    let dir = match kind {
        "mods" => root.join("mods"),
        "resourcepacks" => root.join("resourcepacks"),
        "shaderpacks" => root.join("shaderpacks"),
        "saves" => root.join("saves"),
        _ => return Err("Categoría de contenido no válida".into()),
    };
    let Ok(entries) = fs::read_dir(&dir) else {
        return Ok(Vec::new());
    };
    let mut items = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(file_name) = path.file_name().and_then(|name| name.to_str()).map(str::to_string) else {
            continue;
        };
        if file_name.starts_with('.') {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let is_dir = meta.is_dir();
        let include = match kind {
            "mods" => meta.is_file(),
            "saves" => is_dir,
            "resourcepacks" => is_dir || matches!(extension.as_str(), "zip" | "mcpack"),
            "shaderpacks" => is_dir || extension == "zip",
            _ => false,
        };
        if !include || (is_dir && file_name == SKIN_PACK_DIR && kind == "resourcepacks") {
            continue;
        }
        let name = if meta.is_file() {
            path.file_stem()
                .and_then(|name| name.to_str())
                .unwrap_or(&file_name)
                .to_string()
        } else {
            file_name.clone()
        };
        let size = if is_dir { dir_size(&path) } else { meta.len() };
        items.push(ContentItem {
            name,
            kind: kind.to_string(),
            cover: cover_for(&path, kind).map(|path| path.to_string_lossy().to_string()),
            path: path.to_string_lossy().to_string(),
            id: file_name,
            size,
            modified: modified_secs(&meta),
        });
    }
    items.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(items)
}

fn cover_for(path: &Path, kind: &str) -> Option<PathBuf> {
    let (bytes, modified, length, source) = if path.is_dir() {
        let candidates = cover_candidates_dir(path, kind);
        let mut found = None;
        for name in candidates {
            let cover = path.join(&name);
            let Ok(meta) = fs::metadata(&cover) else {
                continue;
            };
            if !meta.is_file() || meta.len() > MAX_ICON_BYTES {
                continue;
            }
            let Ok(raw) = fs::read(&cover) else {
                continue;
            };
            if image::load_from_memory(&raw).is_ok() {
                found = Some((raw, modified_secs(&meta), meta.len(), name));
                break;
            }
        }
        found?
    } else {
        let meta = fs::metadata(path).ok()?;
        let archive_meta = (modified_secs(&meta), meta.len());
        let file = File::open(path).ok()?;
        let mut archive = ZipArchive::new(file).ok()?;
        let candidates = cover_candidates_archive(&mut archive, kind);
        let mut found = None;
        for name in candidates {
            let Ok(mut entry) = archive.by_name(&name) else {
                continue;
            };
            if entry.size() > MAX_ICON_BYTES {
                continue;
            }
            let mut raw = Vec::new();
            if entry
                .by_ref()
                .take(MAX_ICON_BYTES + 1)
                .read_to_end(&mut raw)
                .is_err()
                || raw.len() as u64 > MAX_ICON_BYTES
            {
                continue;
            }
            if image::load_from_memory(&raw).is_ok() {
                found = Some((raw, archive_meta.0, archive_meta.1, name));
                break;
            }
        }
        found?
    };
    let cache = cache_dir();
    fs::create_dir_all(&cache).ok()?;
    let modified_text = modified.to_string();
    let length_text = length.to_string();
    let path_text = path.to_string_lossy();
    let key = cache_hash(&[&path_text, kind, &modified_text, &length_text, &source]);
    let thumb_path = cache.join(format!("{key}.png"));
    if thumb_path.is_file() {
        return Some(thumb_path);
    }
    let image = image::load_from_memory(&bytes).ok()?;
    let thumb = image.thumbnail(MAX_ICON_SIDE, MAX_ICON_SIDE);
    thumb
        .save_with_format(&thumb_path, image::ImageFormat::Png)
        .ok()?;
    Some(thumb_path)
}

fn cover_candidates_dir(path: &Path, kind: &str) -> Vec<String> {
    if kind != "mods" {
        return ["pack.png", "icon.png"]
            .into_iter()
            .filter(|name| path.join(name).is_file())
            .map(str::to_string)
            .collect();
    }
    let mut names = Vec::new();
    collect_png_names(path, path, 0, &mut names);
    sort_cover_names(&mut names);
    names
}

fn collect_png_names(base: &Path, dir: &Path, depth: usize, out: &mut Vec<String>) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_symlink() {
            continue;
        }
        if meta.is_dir() {
            collect_png_names(base, &path, depth + 1, out);
        } else if name.to_ascii_lowercase().ends_with(".png") {
            if let Ok(relative) = path.strip_prefix(base) {
                let relative = relative.to_string_lossy().replace('\\', "/");
                if cover_rank(&relative).is_some() {
                    out.push(relative);
                }
            }
        }
    }
}

fn cover_candidates_archive(archive: &mut ZipArchive<File>, kind: &str) -> Vec<String> {
    if kind != "mods" {
        return ["pack.png", "icon.png"]
            .into_iter()
            .filter(|name| archive.by_name(name).is_ok())
            .map(str::to_string)
            .collect();
    }
    let mut names = Vec::new();
    for index in 0..archive.len() {
        let Ok(entry) = archive.by_index(index) else {
            continue;
        };
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        if cover_rank(&name).is_some() {
            names.push(name);
        }
    }
    sort_cover_names(&mut names);
    names
}

fn sort_cover_names(names: &mut Vec<String>) {
    names.retain(|name| cover_rank(name).is_some());
    names.sort_by(|a, b| {
        cover_rank(a)
            .cmp(&cover_rank(b))
            .then_with(|| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()))
    });
    names.dedup();
}

fn cover_rank(name: &str) -> Option<(u8, usize, usize)> {
    let lower = name.replace('\\', "/").to_ascii_lowercase();
    if !lower.ends_with(".png") || lower.starts_with("meta-inf/") {
        return None;
    }
    let depth = lower.matches('/').count();
    let base = lower.rsplit('/').next().unwrap_or("");
    let rank = if lower == "pack.png" {
        0
    } else if lower == "icon.png" {
        1
    } else if base == "icon.png" {
        2
    } else if base.starts_with("icon") {
        3
    } else if base.contains("logo") {
        4
    } else if depth == 0 {
        5
    } else {
        6
    };
    Some((rank, depth, base.len()))
}

fn dir_size(path: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0;
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_symlink() {
            continue;
        }
        if meta.is_dir() {
            total += dir_size(&entry.path());
        } else {
            total += meta.len();
        }
    }
    total
}

fn modified_secs(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
        .unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_secs())
                .unwrap_or(0)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_formats_for_legacy_and_modern() {
        assert_eq!(fallback_pack_format("1.7.10"), 1);
        assert_eq!(fallback_pack_format("1.8.9"), 1);
        assert_eq!(fallback_pack_format("1.12.2"), 3);
        assert_eq!(fallback_pack_format("1.20.1"), 15);
        assert_eq!(fallback_pack_format("1.21.1"), 34);
        assert_eq!(fallback_pack_format("26.3"), 99);
    }

    #[test]
    fn edits_resource_pack_list_preserving_entries() {
        assert_eq!(
            edit_list("[\"vanilla\"]", SKIN_PACK_ENTRY, true).as_deref(),
            Some("[\"vanilla\",\"file/auera-skin\"]")
        );
        assert_eq!(
            edit_list("[\"vanilla\",\"file/auera-skin\"]", SKIN_PACK_ENTRY, false).as_deref(),
            Some("[\"vanilla\"]")
        );
    }

    #[test]
    fn skin_pack_metadata_matches_game_version() {
        let legacy = pack_metadata(1);
        let legacy_pack = legacy.get("pack").unwrap();
        assert_eq!(legacy_pack.get("pack_format").and_then(|v| v.as_u64()), Some(1));
        assert!(legacy_pack.get("min_format").is_none());
        assert!(legacy_pack.get("max_format").is_none());
        assert!(legacy_pack.get("supported_formats").is_none());

        let modern = pack_metadata(97);
        let modern_pack = modern.get("pack").unwrap();
        assert_eq!(modern_pack.get("pack_format").and_then(|v| v.as_u64()), Some(97));
        assert_eq!(modern_pack.get("min_format").and_then(|v| v.as_u64()), Some(97));
        assert_eq!(modern_pack.get("max_format").and_then(|v| v.as_u64()), Some(999));
        assert!(modern_pack.get("supported_formats").is_none());
    }

    #[test]
    fn cover_ranking_prefers_mod_icons_and_skips_metadata() {
        assert_eq!(cover_rank("META-INF/icon.png"), None);
        assert_eq!(cover_rank("notes.txt"), None);
        let mut names = vec![
            "assets/example/logo.png".to_string(),
            "icon_64.png".to_string(),
            "META-INF/icon.png".to_string(),
            "assets/example/icon.png".to_string(),
            "icon.png".to_string(),
            "pack.png".to_string(),
            "textures/random.png".to_string(),
        ];
        sort_cover_names(&mut names);
        assert_eq!(
            names,
            vec![
                "pack.png",
                "icon.png",
                "assets/example/icon.png",
                "icon_64.png",
                "assets/example/logo.png",
                "textures/random.png",
            ]
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>()
        );
    }
}
