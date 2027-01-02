pub mod desktop;
pub mod emulation;
pub mod epic;
pub mod folders;
pub mod heroic;
pub mod hydra;
pub mod steam;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::model::{title_key, Game, Platform};

const SKIP_DIRS: [&str; 13] = [
    "redist",
    "_commonredist",
    "redistributables",
    "vcredist",
    "directx",
    "dotnet",
    "support",
    "tools",
    "installer",
    "installers",
    "crashreport",
    "crashreports",
    "engine",
];

const SKIP_EXES: [&str; 12] = [
    "unins",
    "dxsetup",
    "dxwebsetup",
    "vcredist",
    "ue4prereqsetup",
    "ue5prereqsetup",
    "crashreport",
    "unitycrashhandler",
    "dotnetfx",
    "oalinst",
    "setup",
    "install",
];

const SCAN_WORKERS: usize = 2;

#[derive(Clone, Copy)]
enum ScanSource {
    Steam,
    Epic,
    Heroic,
    Hydra,
    Desktop,
    Emulation,
}

fn scan_source(source: ScanSource, cfg: &Config) -> Vec<Game> {
    let mut games = Vec::new();
    match source {
        ScanSource::Steam => steam::scan(&mut games),
        ScanSource::Epic => epic::scan(&mut games),
        ScanSource::Heroic => heroic::scan(&mut games),
        ScanSource::Hydra => hydra::scan(&mut games),
        // El launcher «Escritorio» cubre los accesos .desktop y las carpetas vigiladas.
        ScanSource::Desktop => {
            desktop::scan(&mut games);
            folders::scan(&cfg.watched_folders, &mut games);
        }
        ScanSource::Emulation => games = emulation::scan(cfg),
    }
    games
}

pub fn scan_all(cfg: &Config) -> Vec<Game> {
    let mut sources = Vec::new();
    if cfg.scan_steam {
        sources.push(ScanSource::Steam);
    }
    if cfg.scan_epic {
        sources.push(ScanSource::Epic);
    }
    if cfg.scan_heroic {
        sources.push(ScanSource::Heroic);
    }
    if cfg.scan_hydra {
        sources.push(ScanSource::Hydra);
    }
    if cfg.scan_desktop {
        sources.push(ScanSource::Desktop);
    }
    sources.push(ScanSource::Emulation);

    let workers = sources.len().min(SCAN_WORKERS);
    let batches: Vec<Vec<Game>> = if workers <= 1 {
        sources
            .iter()
            .map(|source| scan_source(*source, cfg))
            .collect()
    } else {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let mut slots: Vec<Option<Vec<Game>>> = (0..sources.len()).map(|_| None).collect();
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..workers)
                .map(|_| {
                    scope.spawn(|| {
                        let mut batches = Vec::new();
                        loop {
                            let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some(source) = sources.get(index) else {
                                break;
                            };
                            batches.push((index, scan_source(*source, cfg)));
                        }
                        batches
                    })
                })
                .collect();
            for handle in handles {
                if let Ok(batches) = handle.join() {
                    for (index, games) in batches {
                        slots[index] = Some(games);
                    }
                }
            }
        });
        slots.into_iter().map(Option::unwrap_or_default).collect()
    };

    let mut games = Vec::new();
    for batch in batches {
        games.extend(batch);
    }

    // Un mismo juego puede llegar por launcher y por carpeta vigilada: se
    // conserva el primero (más metadatos) y se descarta el resto.
    let mut seen_dirs = HashSet::new();
    let mut seen_exes = HashSet::new();
    let mut seen_titles = HashSet::new();
    games.retain(|g| {
        if g.source == crate::model::Source::Emulation {
            // Varios ISOs pueden compartir carpeta: solo se deduplica por ejecutable.
            return g
                .executable
                .as_ref()
                .map(|exe| seen_exes.insert(exe.clone()))
                .unwrap_or(true);
        }
        let key = title_key(&g.title);
        seen_dirs.insert(g.install_dir.clone())
            && g
                .executable
                .as_ref()
                .map(|exe| seen_exes.insert(exe.clone()))
                .unwrap_or(true)
            && (key.is_empty() || seen_titles.insert(key))
    });
    games.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    games
}

/// Aplicaciones emuladoras que algunos escritorios publican con categoría
/// `Game` (PCSX2, RetroArch...) o que pueden aparecer en carpetas vigiladas.
/// No son juegos y no deben entrar en la biblioteca.
pub(crate) fn is_emulator_app(title: &str, executable: &Path) -> bool {
    const EMULATORS: [&str; 24] = [
        "dolphin",
        "pcsx2",
        "rpcs3",
        "retroarch",
        "duckstation",
        "ppsspp",
        "yuzu",
        "ryujinx",
        "cemu",
        "citra",
        "lime3ds",
        "azahar",
        "desmume",
        "melonds",
        "mgba",
        "nestopia",
        "snes9x",
        "bsnes",
        "mupen64plus",
        "primehack",
        "shadps4",
        "flycast",
        "emulationstation",
        "xemu",
    ];
    let binary = executable
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    let title = normalize(title);
    EMULATORS.iter().any(|name| {
        binary == *name
            || binary.starts_with(&format!("{name}-"))
            || binary.starts_with(&format!("{name}_"))
            || binary.starts_with(&format!("{name}."))
            || title == normalize(name)
    }) || title.contains("emulator")
}

pub fn home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

pub fn steam_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(path) = std::env::var("STEAM_COMPAT_CLIENT_INSTALL_PATH") {
        roots.push(PathBuf::from(path));
    }
    let home = home_dir();
    roots.push(home.join(".steam/steam"));
    roots.push(home.join(".steam/root"));
    roots.push(home.join(".local/share/Steam"));
    roots.push(home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"));
    if let Ok(pf) = std::env::var("ProgramFiles(x86)") {
        roots.push(PathBuf::from(pf).join("Steam"));
    }
    if let Ok(pf) = std::env::var("ProgramFiles") {
        roots.push(PathBuf::from(pf).join("Steam"));
    }
    roots.retain(|p| p.join("steamapps").is_dir());
    roots.dedup();
    roots
}

/// Busca el ejecutable principal de un juego descartando redistribuibles.
pub fn find_executable(dir: &Path, hints: &[String]) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    collect_executables(dir, 0, &mut candidates);

    let mut best: Option<(i32, u64, PathBuf)> = None;
    for path in candidates {
        let stem = normalize(&path.file_stem().unwrap_or_default().to_string_lossy());
        let name = normalize(&path.file_name().unwrap_or_default().to_string_lossy());
        if SKIP_EXES
            .iter()
            .any(|skip| stem.starts_with(skip) || name.contains(skip))
        {
            continue;
        }
        let mut score = 0i32;
        for hint in hints {
            let hint = normalize(hint);
            if hint.is_empty() {
                continue;
            }
            if stem == hint {
                score += 1000;
            } else if stem.contains(&hint) || hint.contains(&stem) {
                score += 300;
            } else if hint
                .split_whitespace()
                .any(|word| word.len() > 3 && stem.contains(word))
            {
                score += 120;
            }
        }
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let rank = score * 1_000_000 + (size.min(999_999) as i32);
        if best.as_ref().map(|(r, _, _)| rank > *r).unwrap_or(true) {
            best = Some((rank, size, path));
        }
    }
    best.map(|(_, _, path)| path)
}

fn collect_executables(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 3 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if path.is_dir() {
            if !SKIP_DIRS.contains(&name.as_str()) && !name.starts_with('.') {
                collect_executables(&path, depth + 1, out);
            }
            continue;
        }
        if is_launchable(&path) {
            out.push(path);
        }
    }
}

pub(super) fn is_launchable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    if matches!(ext, "exe" | "sh" | "appimage" | "AppImage") {
        return is_runnable(path, ext);
    }
    is_native_executable(path)
}

fn is_runnable(path: &Path, ext: &str) -> bool {
    if ext.eq_ignore_ascii_case("exe") {
        return true;
    }
    #[cfg(unix)]
    {
        if let Ok(meta) = std::fs::metadata(path) {
            use std::os::unix::fs::PermissionsExt;
            return meta.permissions().mode() & 0o111 != 0;
        }
    }
    let _ = ext;
    false
}

/// Ejecutables nativos de Linux sin extensión: ELF o scripts con shebang.
/// Se exige permiso de ejecución y se descartan bibliotecas compartidas.
fn is_native_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::io::Read;
        use std::os::unix::fs::PermissionsExt;

        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            return false;
        };
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".so")
            || lower.contains(".so.")
            || lower.ends_with(".dylib")
            || lower.ends_with(".dll")
            || lower.ends_with(".a")
            || lower.ends_with(".o")
        {
            return false;
        }
        let Ok(meta) = std::fs::metadata(path) else {
            return false;
        };
        if meta.permissions().mode() & 0o111 == 0 {
            return false;
        }
        let Ok(mut file) = std::fs::File::open(path) else {
            return false;
        };
        let mut magic = [0u8; 4];
        if file.read_exact(&mut magic).is_err() {
            return false;
        }
        magic == *b"\x7fELF" || magic.starts_with(b"#!")
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        false
    }
}

pub fn detect_platform(executable: Option<&PathBuf>) -> Platform {
    match executable {
        Some(path) => Platform::from_executable(path),
        None => Platform::current(),
    }
}

pub fn normalize(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Fecha RFC3339 (`2026-11-23T05:43:51.712Z` o con offset) a segundos UNIX.
pub fn parse_timestamp(raw: &str) -> Option<i64> {
    let (date, rest) = raw.split_once('T')?;
    let mut parts = date.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;

    let (clock, offset) = if let Some(clock) = rest.strip_suffix('Z') {
        (clock, 0)
    } else if let Some(index) = rest.rfind('+') {
        (&rest[..index], parse_offset(&rest[index + 1..])?)
    } else if let Some(index) = rest.rfind('-') {
        (&rest[..index], -parse_offset(&rest[index + 1..])?)
    } else {
        (rest, 0)
    };

    let mut clock = clock.split(':');
    let hour: i64 = clock.next()?.parse().ok()?;
    let minute: i64 = clock.next()?.parse().ok()?;
    let second: f64 = clock.next()?.parse().ok()?;

    // Días desde 1970 con el algoritmo civil de Howard Hinnant.
    let adjusted_year = year - i64::from(month <= 2);
    let era = adjusted_year.div_euclid(400);
    let year_of_era = adjusted_year - era * 400;
    let shifted_month = (month + 9) % 12;
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;

    Some(days * 86_400 + hour * 3_600 + minute * 60 + second as i64 - offset)
}

fn parse_offset(raw: &str) -> Option<i64> {
    let (hours, minutes) = raw.split_once(':')?;
    let hours: i64 = hours.parse().ok()?;
    let minutes: i64 = minutes.parse().ok()?;
    Some(hours * 3_600 + minutes * 60)
}

pub fn dir_size(path: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| {
            let path = entry.path();
            let meta = match entry.metadata() {
                Ok(meta) => meta,
                Err(_) => return 0,
            };
            if meta.is_dir() {
                dir_size(&path)
            } else {
                meta.len()
            }
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconoce_aplicaciones_emuladoras() {
        assert!(is_emulator_app("PCSX2", Path::new("/apps/pcsx2-v2.0.AppImage")));
        assert!(is_emulator_app("Dolphin Emulator", Path::new("/apps/Dolphin-x64.AppImage")));
        assert!(is_emulator_app("RetroArch", Path::new("/usr/bin/retroarch")));
        assert!(!is_emulator_app("Celeste", Path::new("/games/Celeste/Celeste")));
        assert!(!is_emulator_app("Dolphin's Dream", Path::new("/games/DolphinDream/DolphinDream")));
    }

    #[cfg(unix)]
    #[test]
    fn detecta_ejecutables_nativos_sin_extension() {
        use std::os::unix::fs::PermissionsExt;

        let root = std::env::temp_dir().join(format!(
            "auera_native_scan_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let elf = root.join("Borderlands2");
        std::fs::write(&elf, b"\x7fELF\x02\x01\x01\x00gamelogic").unwrap();
        std::fs::set_permissions(&elf, std::fs::Permissions::from_mode(0o755)).unwrap();

        let script = root.join("run-game");
        std::fs::write(&script, b"#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

        let data = root.join("datos");
        std::fs::write(&data, b"\x7fELF\x02\x01\x01\x00").unwrap();
        std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o644)).unwrap();

        let library = root.join("libgame.so");
        std::fs::write(&library, b"\x7fELF\x02\x01\x01\x00").unwrap();
        std::fs::set_permissions(&library, std::fs::Permissions::from_mode(0o755)).unwrap();

        let mut found = Vec::new();
        collect_executables(&root, 0, &mut found);
        assert!(found.contains(&elf));
        assert!(found.contains(&script));
        assert!(!found.contains(&data));
        assert!(!found.contains(&library));
        assert_eq!(
            find_executable(&root, &["Borderlands 2".into()]),
            Some(elf)
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
