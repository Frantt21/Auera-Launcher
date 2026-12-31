use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::model::{Emulator, Game, Platform, Source};
use crate::prefix;
use super::{home_dir, normalize};

const MAX_DEPTH: usize = 6;
const MAX_FILES: usize = 20_000;
const IMAGE_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "webp", "avif"];

const DOLPHIN_ROM_EXTENSIONS: [&str; 8] =
    ["iso", "gcm", "rvz", "wbfs", "wia", "ciso", "gcz", "nkit"];
const PCSX2_ROM_EXTENSIONS: [&str; 3] = ["iso", "chd", "cso"];

const WII_MAGIC: [u8; 4] = [0x5D, 0x1C, 0x9E, 0xA3];
const GC_MAGIC: [u8; 4] = [0xC2, 0x33, 0x9F, 0x3D];

const DOLPHIN_NAMES: [&str; 6] = [
    "dolphin-emu",
    "dolphin-emu-qt2",
    "dolphin-emu-wx",
    "dolphin",
    "Dolphin.exe",
    "DolphinWx.exe",
];
const PCSX2_NAMES: [&str; 7] = [
    "pcsx2-qt",
    "pcsx2",
    "PCSX2",
    "pcsx2-avx2",
    "pcsx2-qt.exe",
    "pcsx2.exe",
    "PCSX2.exe",
];

pub fn scan(cfg: &Config) -> Vec<Game> {
    let mut games = Vec::new();
    if cfg.dolphin_enabled {
        scan_emulator(Emulator::Dolphin, cfg, &mut games);
    }
    if cfg.pcsx2_enabled {
        scan_emulator(Emulator::Pcsx2, cfg, &mut games);
    }
    games.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    games
}

pub fn emulator_enabled(emulator: Emulator, cfg: &Config) -> bool {
    match emulator {
        Emulator::Dolphin => cfg.dolphin_enabled,
        Emulator::Pcsx2 => cfg.pcsx2_enabled,
    }
}

pub fn resolve_executable(emulator: Emulator, cfg: &Config) -> Option<PathBuf> {
    let (manual, names) = match emulator {
        Emulator::Dolphin => (cfg.dolphin_path.as_ref(), &DOLPHIN_NAMES[..]),
        Emulator::Pcsx2 => (cfg.pcsx2_path.as_ref(), &PCSX2_NAMES[..]),
    };

    if let Some(raw) = manual {
        let path = prefix::expand(&raw.to_string_lossy());
        if path.is_file() {
            return Some(path);
        }
        if path.is_dir() {
            if let Some(found) = find_in_dir(&path, names, 3) {
                return Some(found);
            }
        }
    }

    if let Some(path) = search_path(names) {
        return Some(path);
    }
    common_executable_paths(emulator, names)
        .into_iter()
        .find(|path| path.is_file())
}

fn search_path(names: &[&str]) -> Option<PathBuf> {
    let raw = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&raw) {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn common_executable_paths(emulator: Emulator, names: &[&str]) -> Vec<PathBuf> {
    let home = home_dir();
    let mut dirs = vec![
        PathBuf::from("/usr/bin"),
        PathBuf::from("/usr/local/bin"),
        PathBuf::from("/app/bin"),
        PathBuf::from("/var/lib/flatpak/exports/bin"),
        home.join(".local/share/flatpak/exports/bin"),
        PathBuf::from("/Applications"),
        home.join("Applications"),
    ];
    if let Some(config) = dirs::config_dir() {
        dirs.push(config.join("Dolphin"));
        dirs.push(config.join("PCSX2"));
    }
    if let Ok(pf) = std::env::var("ProgramFiles") {
        let pf = PathBuf::from(pf);
        dirs.push(pf.join("Dolphin"));
        dirs.push(pf.join("PCSX2"));
    }
    if let Ok(pf) = std::env::var("ProgramFiles(x86)") {
        let pf = PathBuf::from(pf);
        dirs.push(pf.join("Dolphin"));
        dirs.push(pf.join("PCSX2"));
    }
    dirs.push(PathBuf::from("/app/bin"));
    dirs.push(PathBuf::from("/usr/games"));

    let mut out = Vec::new();
    match emulator {
        Emulator::Dolphin => {
            out.push(PathBuf::from(
                "/var/lib/flatpak/exports/bin/org.DolphinEmu.dolphin-emu",
            ));
            out.push(home.join(
                ".local/share/flatpak/exports/bin/org.DolphinEmu.dolphin-emu",
            ));
            out.push(PathBuf::from("/Applications/Dolphin.app/Contents/MacOS/Dolphin"));
            out.push(home.join("Applications/Dolphin.app/Contents/MacOS/Dolphin"));
        }
        Emulator::Pcsx2 => {
            out.push(PathBuf::from(
                "/var/lib/flatpak/exports/bin/net.pcsx2.PCSX2",
            ));
            out.push(home.join(".local/share/flatpak/exports/bin/net.pcsx2.PCSX2"));
            out.push(PathBuf::from("/Applications/PCSX2.app/Contents/MacOS/PCSX2"));
            out.push(home.join("Applications/PCSX2.app/Contents/MacOS/PCSX2"));
        }
    }
    for dir in dirs {
        for name in names {
            out.push(dir.join(name));
        }
    }
    out
}

fn find_in_dir(dir: &Path, names: &[&str], depth: usize) -> Option<PathBuf> {
    if depth == 0 {
        return None;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return None;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in &paths {
        if path.is_file() {
            let file_name = path.file_name().and_then(|name| name.to_str()).unwrap_or("");
            if names.iter().any(|name| file_name.eq_ignore_ascii_case(name)) {
                return Some(path.clone());
            }
        }
    }
    for path in paths {
        if path.is_dir() {
            if let Some(found) = find_in_dir(&path, names, depth - 1) {
                return Some(found);
            }
        }
    }
    None
}

fn scan_emulator(emulator: Emulator, cfg: &Config, games: &mut Vec<Game>) {
    let extensions = match emulator {
        Emulator::Dolphin => &DOLPHIN_ROM_EXTENSIONS[..],
        Emulator::Pcsx2 => &PCSX2_ROM_EXTENSIONS[..],
    };
    let roots = game_roots(emulator, cfg);
    let mut seen_dirs = HashSet::new();
    let mut seen_files = HashSet::new();
    let mut files = Vec::new();
    for root in roots {
        collect_roms(&root, extensions, 0, &mut seen_dirs, &mut files);
        if files.len() >= MAX_FILES {
            break;
        }
    }
    for path in files {
        let canonical = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if !seen_files.insert(canonical.clone()) {
            continue;
        }
        if let Some(game) = rom_game(emulator, &path, &canonical) {
            games.push(game);
        }
    }
}

fn game_roots(emulator: Emulator, cfg: &Config) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    match emulator {
        Emulator::Dolphin => {
            if let Some(path) = cfg.dolphin_games_path.as_ref() {
                roots.push(prefix::expand(&path.to_string_lossy()));
            }
            for file in emulator_ini_files(emulator) {
                roots.extend(ini_paths(&file));
            }
        }
        Emulator::Pcsx2 => {
            if let Some(path) = cfg.pcsx2_games_path.as_ref() {
                roots.push(prefix::expand(&path.to_string_lossy()));
            }
            for file in emulator_ini_files(emulator) {
                roots.extend(ini_paths(&file));
            }
        }
    }
    roots.extend(default_game_roots(emulator));

    let mut dedup = HashSet::new();
    roots.retain(|root| {
        if !root.is_dir() {
            return false;
        }
        let key = std::fs::canonicalize(root).unwrap_or_else(|_| root.clone());
        dedup.insert(key)
    });
    roots
}

fn default_game_roots(emulator: Emulator) -> Vec<PathBuf> {
    let home = home_dir();
    let docs = dirs::document_dir();
    let mut roots = Vec::new();
    match emulator {
        Emulator::Dolphin => {
            for value in [
                "Dolphin Games",
                "Games/GameCube",
                "Games/Wii",
                "Games/GC",
                "Games/Wii Games",
                "ROMs/GameCube",
                "ROMs/Wii",
                "ROMs/gc",
                "ROMs/wii",
                "Emulation/roms/gc",
                "Emulation/roms/wii",
                "Emulation/roms/gamecube",
                "Emulation/roms/wii",
            ] {
                roots.push(home.join(value));
            }
        }
        Emulator::Pcsx2 => {
            for value in [
                "PCSX2 Games",
                "Games/PS2",
                "Games/PS2 Games",
                "ROMs/PS2",
                "ROMs/ps2",
                "Emulation/roms/ps2",
                "Emulation/roms/ps2",
            ] {
                roots.push(home.join(value));
            }
            if let Some(docs) = docs {
                roots.push(docs.join("PCSX2/games"));
            }
        }
    }
    roots
}

fn emulator_ini_files(emulator: Emulator) -> Vec<PathBuf> {
    let home = home_dir();
    let mut files = Vec::new();
    let config_base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(dirs::config_dir);
    match emulator {
        Emulator::Dolphin => {
            if let Some(base) = config_base {
                files.push(base.join("dolphin-emu/Dolphin.ini"));
            }
            files.push(home.join(".config/dolphin-emu/Dolphin.ini"));
            files.push(home.join(".var/app/org.DolphinEmu.dolphin-emu/config/dolphin-emu/Dolphin.ini"));
            files.push(home.join("Library/Application Support/Dolphin/Dolphin.ini"));
        }
        Emulator::Pcsx2 => {
            if let Some(base) = config_base {
                files.push(base.join("PCSX2/PCSX2.ini"));
                files.push(base.join("PCSX2/inis/PCSX2.ini"));
            }
            files.push(home.join(".config/PCSX2/PCSX2.ini"));
            files.push(home.join(".config/PCSX2/inis/PCSX2.ini"));
            files.push(home.join(".var/app/net.pcsx2.PCSX2/config/PCSX2/PCSX2.ini"));
            files.push(home.join(".var/app/net.pcsx2.PCSX2/config/PCSX2/inis/PCSX2.ini"));
            if let Some(docs) = dirs::document_dir() {
                files.push(docs.join("PCSX2/inis/PCSX2.ini"));
            }
            files.push(home.join("Library/Application Support/PCSX2/inis/PCSX2.ini"));
        }
    }
    files
}

fn ini_paths(file: &Path) -> Vec<PathBuf> {
    let Ok(text) = std::fs::read_to_string(file) else {
        return Vec::new();
    };
    let mut paths = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('[') || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let Some((key, raw)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let wanted = key.contains("isopath")
            || key.contains("gamespath")
            || key.contains("rompath")
            || key.contains("recursivepath")
            || key == "recursivepaths";
        if !wanted {
            continue;
        }
        let raw = raw.trim().trim_matches('"');
        for entry in raw.split([';', '|']) {
            let entry = entry.trim().trim_matches('"');
            if entry.is_empty() {
                continue;
            }
            paths.push(prefix::expand(entry));
        }
    }
    paths
}

fn collect_roms(
    dir: &Path,
    extensions: &[&str],
    depth: usize,
    seen_dirs: &mut HashSet<PathBuf>,
    out: &mut Vec<PathBuf>,
) {
    if depth > MAX_DEPTH || out.len() >= MAX_FILES {
        return;
    }
    let key = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    if !seen_dirs.insert(key) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if out.len() >= MAX_FILES {
            return;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if path.is_dir() {
            if lower.starts_with('.') || skip_directory(&lower) {
                continue;
            }
            collect_roms(&path, extensions, depth + 1, seen_dirs, out);
            continue;
        }
        if !path.is_file() {
            continue;
        }
        let supported = if lower.ends_with(".nkit.iso") {
            extensions.contains(&"iso")
        } else {
            path.extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| extensions.iter().any(|allowed| ext.eq_ignore_ascii_case(allowed)))
                .unwrap_or(false)
        };
        if supported {
            out.push(path);
        }
    }
}

fn skip_directory(name: &str) -> bool {
    matches!(
        name,
        "bios"
            | "cache"
            | "covers"
            | "screenshots"
            | "states"
            | "savestates"
            | "memcards"
            | "logs"
            | "cheats"
            | "patches"
            | "shaders"
            | "resources"
            | "textures"
    )
}

fn rom_game(emulator: Emulator, path: &Path, canonical: &Path) -> Option<Game> {
    let console = detect_console(emulator, path)?;
    let title = clean_title(path);
    let id = format!(
        "emulation:{}:{:016x}",
        emulator.key(),
        fnv1a(canonical.to_string_lossy().as_bytes())
    );
    let install_dir = path.parent().filter(|parent| !parent.as_os_str().is_empty())?.to_path_buf();
    let mut game = Game::new(id, title.clone(), Source::Emulation, install_dir);
    game.emulator = Some(emulator);
    game.console = Some(console.to_string());
    game.executable = Some(path.to_path_buf());
    game.platform = Platform::current();
    game.size_bytes = std::fs::metadata(path).ok().map(|meta| meta.len());
    game.art.cover = local_cover(emulator, path, &title);
    Some(game)
}

fn detect_console(emulator: Emulator, path: &Path) -> Option<&'static str> {
    match emulator {
        Emulator::Pcsx2 => {
            if path
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| ext.eq_ignore_ascii_case("iso"))
                .unwrap_or(false)
                && dolphin_console(path).is_some()
            {
                return None;
            }
            Some("PS2")
        }
        Emulator::Dolphin => {
            let ext = path
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let lower_name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ext == "iso" {
                return dolphin_console(path);
            }
            if ext == "gcm" {
                return Some("GameCube");
            }
            if let Some(console) = dolphin_console(path) {
                return Some(console);
            }
            if lower_name.ends_with(".nkit.iso") {
                return None;
            }
            Some(match ext.as_str() {
                "wbfs" | "wia" | "rvz" => "Wii",
                _ => "GameCube",
            })
        }
    }
}

fn dolphin_console(path: &Path) -> Option<&'static str> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).ok()?;
    let mut header = [0u8; 32];
    file.read_exact(&mut header).ok()?;
    if header[0x18..0x1C] == WII_MAGIC {
        Some("Wii")
    } else if header[0x1C..0x20] == GC_MAGIC {
        Some("GameCube")
    } else {
        None
    }
}

fn clean_title(path: &Path) -> String {
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("Juego");
    let lower = name.to_ascii_lowercase();
    let raw_stem = if lower.ends_with(".nkit.iso") {
        &name[..name.len() - 9]
    } else {
        Path::new(name)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or(name)
    };
    let mut out = String::with_capacity(raw_stem.len());
    let mut depth = 0usize;
    for ch in raw_stem.chars() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    let cleaned: String = out
        .chars()
        .map(|ch| if matches!(ch, '_' | '.') { ' ' } else { ch })
        .collect();
    let title = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if title.is_empty() {
        raw_stem.replace(['_', '.'], " ")
    } else {
        title
    }
}

fn local_cover(emulator: Emulator, rom: &Path, title: &str) -> Option<PathBuf> {
    let parent = rom.parent()?;
    let raw_stem = rom.file_stem().and_then(|stem| stem.to_str()).unwrap_or("");
    let mut candidates = vec![normalize(raw_stem), normalize(title)];
    if let Some(parent_name) = parent.file_name().and_then(|name| name.to_str()) {
        if parent_name.len() > 1 {
            candidates.push(normalize(parent_name));
        }
    }
    candidates.retain(|value| !value.is_empty());
    candidates.sort();
    candidates.dedup();

    let mut dirs = vec![
        parent.to_path_buf(),
        parent.join("covers"),
        parent.join("cover"),
        parent.join("boxart"),
        parent.join("Covers"),
        parent.join("artwork"),
    ];
    if let Some(grandparent) = parent.parent() {
        dirs.push(grandparent.join("covers"));
        dirs.push(grandparent.join("Covers"));
        dirs.push(grandparent.join("boxart"));
    }
    dirs.extend(emulator_cover_dirs(emulator));

    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut matches: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_file() && is_image(path))
            .filter(|path| {
                let stem = path.file_stem().and_then(|stem| stem.to_str()).unwrap_or("");
                let key = normalize(stem);
                candidates.iter().any(|candidate| candidate == &key)
            })
            .collect();
        matches.sort();
        if let Some(source) = matches.into_iter().next() {
            if let Some(cached) = cache_cover(emulator, rom, &source) {
                return Some(cached);
            }
        }
    }
    None
}

fn emulator_cover_dirs(emulator: Emulator) -> Vec<PathBuf> {
    let home = home_dir();
    let mut dirs = Vec::new();
    match emulator {
        Emulator::Dolphin => {
            for value in [
                ".local/share/dolphin-emu/Load/Covers",
                ".var/app/org.DolphinEmu.dolphin-emu/data/dolphin-emu/Load/Covers",
                "Library/Application Support/Dolphin/Load/Covers",
            ] {
                dirs.push(home.join(value));
            }
        }
        Emulator::Pcsx2 => {
            for value in [
                ".local/share/PCSX2/covers",
                ".config/PCSX2/covers",
                ".var/app/net.pcsx2.PCSX2/data/PCSX2/covers",
                ".var/app/net.pcsx2.PCSX2/config/PCSX2/covers",
                "Library/Application Support/PCSX2/covers",
            ] {
                dirs.push(home.join(value));
            }
        }
    }
    dirs
}

fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| {
            IMAGE_EXTENSIONS
                .iter()
                .any(|allowed| ext.eq_ignore_ascii_case(allowed))
        })
        .unwrap_or(false)
}

fn cache_cover(emulator: Emulator, rom: &Path, source: &Path) -> Option<PathBuf> {
    let dir = crate::config::art_dir().join("emulation");
    std::fs::create_dir_all(&dir).ok()?;
    let ext = source
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("png")
        .to_ascii_lowercase();
    let canonical = std::fs::canonicalize(rom).unwrap_or_else(|_| rom.to_path_buf());
    let key = fnv1a(canonical.to_string_lossy().as_bytes());
    let target = dir.join(format!("{}-{key:016x}.{ext}", emulator.key()));
    if !target.is_file() {
        std::fs::copy(source, &target).ok()?;
    }
    Some(target)
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    fn temp_root(label: &str) -> PathBuf {
        let id = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "auera_emulation_{label}_{}_{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fake_iso(path: &Path, magic_offset: usize, magic: [u8; 4]) {
        let mut bytes = vec![0u8; 1024];
        bytes[magic_offset..magic_offset + 4].copy_from_slice(&magic);
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn limpia_titulos_y_etiquetas() {
        assert_eq!(
            clean_title(Path::new("/tmp/Super_Mario.Sunshine (USA) (Rev 1).iso")),
            "Super Mario Sunshine"
        );
        assert_eq!(
            clean_title(Path::new("/tmp/The Legend of Zelda [PAL].nkit.iso")),
            "The Legend of Zelda"
        );
    }

    #[test]
    fn detecta_consolas_por_cabecera() {
        let root = temp_root("consoles");
        let gc = root.join("gc.iso");
        fake_iso(&gc, 0x1C, GC_MAGIC);
        assert_eq!(detect_console(Emulator::Dolphin, &gc), Some("GameCube"));
        assert_eq!(detect_console(Emulator::Pcsx2, &gc), None);

        let wii = root.join("wii.iso");
        fake_iso(&wii, 0x18, WII_MAGIC);
        assert_eq!(detect_console(Emulator::Dolphin, &wii), Some("Wii"));

        let ps2 = root.join("ps2.iso");
        std::fs::write(&ps2, vec![0u8; 1024]).unwrap();
        assert_eq!(detect_console(Emulator::Pcsx2, &ps2), Some("PS2"));
        assert_eq!(detect_console(Emulator::Dolphin, &ps2), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn escanea_isos_y_copia_portada_local() {
        let root = temp_root("scan");
        let roms = root.join("roms");
        std::fs::create_dir_all(roms.join("covers")).unwrap();
        let gc = roms.join("Zelda (USA).iso");
        fake_iso(&gc, 0x1C, GC_MAGIC);
        let ps2 = roms.join("Shadow.iso");
        std::fs::write(&ps2, vec![0u8; 2048]).unwrap();
        let cover = roms.join("covers").join("Zelda.jpg");
        std::fs::write(&cover, b"fake-image").unwrap();

        let mut cfg = Config::default();
        cfg.dolphin_enabled = true;
        cfg.dolphin_games_path = Some(roms.clone());
        let found = scan(&cfg);
        let local: Vec<&Game> = found
            .iter()
            .filter(|game| game.install_dir.starts_with(&root))
            .collect();
        assert_eq!(local.len(), 1);
        assert_eq!(local[0].emulator, Some(Emulator::Dolphin));
        assert_eq!(local[0].console.as_deref(), Some("GameCube"));
        assert_eq!(local[0].title, "Zelda");
        let cached = local[0].art.cover.as_ref().expect("portada local");
        assert!(cached.is_file());
        assert!(cached.starts_with(crate::config::art_dir().join("emulation")));

        cfg.pcsx2_enabled = true;
        cfg.pcsx2_games_path = Some(roms.clone());
        let found = scan(&cfg);
        let local: Vec<&Game> = found
            .iter()
            .filter(|game| game.install_dir.starts_with(&root))
            .collect();
        assert_eq!(local.len(), 2);
        assert!(local.iter().any(|game| game.title == "Shadow"
            && game.emulator == Some(Emulator::Pcsx2)
            && game.console.as_deref() == Some("PS2")));

        let _ = std::fs::remove_dir_all(&root);
        if let Some(path) = local.first().and_then(|game| game.art.cover.clone()) {
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn lee_rutas_de_ini() {
        let root = temp_root("ini");
        let directory = root.join("juegos");
        std::fs::create_dir_all(&directory).unwrap();
        let file = root.join("Dolphin.ini");
        std::fs::write(
            &file,
            format!("[General]\nISOPath0 = {}\nConfirmStop = True\n", directory.display()),
        )
        .unwrap();
        let paths = ini_paths(&file);
        assert_eq!(paths, vec![directory]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
