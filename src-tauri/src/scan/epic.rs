use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use super::{detect_platform, find_executable, home_dir, normalize};
use crate::model::{Game, Platform, Source};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Manifest {
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    install_location: String,
    #[serde(default)]
    launch_executable: String,
    #[serde(default)]
    app_name: String,
    #[serde(default)]
    install_size: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Installation {
    #[serde(default)]
    installation_id: String,
    #[serde(default)]
    complete: bool,
    #[serde(default)]
    deleted: bool,
    #[serde(default)]
    dir: String,
    #[serde(default)]
    platform: String,
    #[serde(default)]
    item_id: String,
    #[serde(default)]
    artifact_id: String,
    #[serde(default)]
    launch_executable: String,
}

#[derive(Debug, Clone)]
pub struct EglInstallation {
    pub installation_id: String,
    pub dir: PathBuf,
    pub item_id: String,
    pub artifact_id: String,
    pub platform: String,
    pub launch_executable: Option<String>,
}

pub fn scan(out: &mut Vec<Game>) {
    let titles = catalog_titles();
    let mut seen = std::collections::HashSet::new();

    for entry in egl_installations() {
        if !seen.insert(entry.dir.clone()) {
            continue;
        }
        if let Some(game) = read_egl(&entry, &titles) {
            out.push(game);
        }
    }

    for dir in manifest_dirs() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry.path().extension().and_then(|e| e.to_str()) != Some("item") {
                continue;
            }
            if let Some(game) = read_manifest(&entry.path()) {
                if seen.insert(game.install_dir.clone()) {
                    out.push(game);
                }
            }
        }
    }
}

pub fn egl_bases() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(data) = dirs::data_dir() {
        dirs.push(data.join("com.epicgames.eglv2"));
    }
    dirs.push(home_dir().join(".local/share/com.epicgames.eglv2"));
    dirs.push(home_dir().join(".var/app/com.epicgames.EpicGamesLauncher/data/com.epicgames.eglv2"));
    dirs.dedup();
    dirs
}

pub fn egl_installations() -> Vec<EglInstallation> {
    let mut latest: HashMap<String, Installation> = HashMap::new();
    for base in egl_bases() {
        let Ok(raw) = std::fs::read_to_string(base.join("installations.jsonl")) else {
            continue;
        };
        for line in raw.lines() {
            let Ok(entry) = serde_json::from_str::<Installation>(line) else {
                continue;
            };
            if entry.installation_id.is_empty() {
                continue;
            }
            if entry.deleted {
                latest.remove(&entry.installation_id);
            } else {
                let keep_previous = latest
                    .get(&entry.installation_id)
                    .map(|previous| previous.complete && !entry.complete)
                    .unwrap_or(false);
                if !keep_previous {
                    latest.insert(entry.installation_id.clone(), entry);
                }
            }
        }
    }

    let mut found: Vec<EglInstallation> = latest
        .into_values()
        .filter(|entry| entry.complete && !entry.dir.is_empty() && !entry.item_id.is_empty())
        .filter_map(|entry| {
            let dir = PathBuf::from(&entry.dir);
            if !dir.is_dir() {
                return None;
            }
            Some(EglInstallation {
                installation_id: entry.installation_id,
                dir,
                item_id: entry.item_id,
                artifact_id: entry.artifact_id,
                platform: entry.platform,
                launch_executable: (!entry.launch_executable.trim().is_empty())
                    .then_some(entry.launch_executable),
            })
        })
        .collect();
    found.sort_by(|a, b| a.dir.cmp(&b.dir));
    found
}

pub fn egl_app_name(game: &Game) -> Option<String> {
    let id = game.id.strip_prefix("epic:")?;
    let install = std::fs::canonicalize(&game.install_dir)
        .unwrap_or_else(|_| game.install_dir.clone());
    for entry in egl_installations() {
        let dir = std::fs::canonicalize(&entry.dir).unwrap_or_else(|_| entry.dir.clone());
        if entry.item_id.eq_ignore_ascii_case(id)
            || entry.artifact_id.eq_ignore_ascii_case(id)
            || entry.installation_id.eq_ignore_ascii_case(id)
            || dir == install
        {
            if !entry.artifact_id.trim().is_empty() {
                return Some(entry.artifact_id);
            }
        }
    }
    None
}

pub fn launcher() -> Option<PathBuf> {
    for name in ["EpicGamesLauncher", "epicgameslauncher", "epic-games-launcher"] {
        if let Some(path) = which(name) {
            return Some(path);
        }
    }

    let home = home_dir();
    for path in [
        home.join("Applications/EpicGamesLauncher-x86_64.appimage"),
        home.join("Applications/EpicGamesLauncher.AppImage"),
        home.join(".local/bin/EpicGamesLauncher"),
        PathBuf::from("/opt/EpicGamesLauncher/EpicGamesLauncher"),
        PathBuf::from("/usr/bin/EpicGamesLauncher"),
    ] {
        if is_executable(&path) {
            return Some(path);
        }
    }

    let mut dirs = vec![
        home.join(".local/share/applications"),
        PathBuf::from("/usr/share/applications"),
        PathBuf::from("/usr/local/share/applications"),
        PathBuf::from("/var/lib/flatpak/exports/share/applications"),
        home.join(".local/share/flatpak/exports/share/applications"),
    ];
    if let Some(data) = dirs::data_dir() {
        dirs.push(data.join("applications"));
    }
    for dir in dirs {
        if let Some(found) = desktop_launcher(&dir) {
            return Some(found);
        }
    }
    None
}

fn desktop_launcher(dir: &Path) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let is_epic = raw.lines().any(|line| {
            line.trim() == "Name=Epic Games"
                || (line.trim().starts_with("Exec=")
                    && (line.contains("EpicGamesLauncher")
                        || line.contains("epicgameslauncher")
                        || line.contains("epic-games-launcher")))
        });
        if !is_epic {
            continue;
        }
        for line in raw.lines() {
            if let Some(exec) = line.strip_prefix("Exec=") {
                if let Some(program) = exec_program(exec) {
                    let name = program
                        .file_name()
                        .map(|name| name.to_string_lossy().to_ascii_lowercase())
                        .unwrap_or_default();
                    let launcher_name = name.contains("epicgameslauncher")
                        || name.contains("epic-games-launcher");
                    if launcher_name && is_executable(&program) {
                        return Some(program);
                    }
                }
            }
        }
    }
    None
}

fn exec_program(exec: &str) -> Option<PathBuf> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote = None;
    let mut escaped = false;
    for c in exec.chars() {
        if escaped {
            current.push(c);
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if let Some(q) = quote {
            if c == q {
                quote = None;
            } else {
                current.push(c);
            }
        } else if c == '\'' || c == '"' {
            quote = Some(c);
        } else if c.is_whitespace() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
        } else {
            current.push(c);
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }

    let mut tokens = tokens.into_iter();
    let first = tokens.next()?;
    if first == "env" {
        return tokens
            .find(|token| !token.contains('='))
            .map(PathBuf::from);
    }
    Some(PathBuf::from(first))
}

fn which(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(program);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .map(|meta| meta.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn read_egl(entry: &EglInstallation, titles: &HashMap<String, String>) -> Option<Game> {
    let executable = entry
        .launch_executable
        .as_ref()
        .map(|exe| entry.dir.join(exe))
        .filter(|path| path.is_file())
        .or_else(|| find_executable(&entry.dir, &[entry.artifact_id.clone()]));

    let title = titles
        .get(&entry.item_id)
        .cloned()
        .or_else(|| alias_title(&entry.artifact_id))
        .or_else(|| alias_title(&entry.dir.file_name()?.to_string_lossy()))
        .unwrap_or_else(|| entry.artifact_id.clone());

    let mut game = Game::new(
        format!("epic:{}", entry.item_id),
        clean_title(&title),
        Source::Epic,
        entry.dir.clone(),
    );
    game.platform = if entry.platform.eq_ignore_ascii_case("windows") {
        Platform::Windows
    } else {
        detect_platform(executable.as_ref())
    };
    game.executable = executable;
    game.size_bytes = manifest_size(&entry.installation_id);
    Some(game)
}

fn manifest_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(program_data) = std::env::var("ProgramData") {
        dirs.push(PathBuf::from(program_data).join("Epic/EpicGamesLauncher/Data/Manifests"));
    }
    dirs.push(home_dir().join(".local/share/Epic/EpicGamesLauncher/Data/Manifests"));
    dirs
}

fn read_manifest(path: &Path) -> Option<Game> {
    let raw = std::fs::read_to_string(path).ok()?;
    let manifest: Manifest = serde_json::from_str(&raw).ok()?;
    let install_dir = PathBuf::from(&manifest.install_location);
    if manifest.display_name.is_empty() || manifest.app_name.is_empty() {
        return None;
    }

    let executable = if manifest.launch_executable.is_empty() {
        find_executable(&install_dir, &[manifest.display_name.clone()])
    } else {
        let path = install_dir.join(&manifest.launch_executable);
        if path.is_file() {
            Some(path)
        } else {
            find_executable(&install_dir, &[manifest.display_name.clone()])
        }
    };

    let mut game = Game::new(
        format!("epic:{}", manifest.app_name),
        clean_title(&manifest.display_name),
        Source::Epic,
        install_dir,
    );
    game.platform = detect_platform(executable.as_ref());
    game.executable = executable;
    game.size_bytes = (manifest.install_size > 0).then_some(manifest.install_size);
    Some(game)
}

fn catalog_titles() -> HashMap<String, String> {
    let mut titles = HashMap::new();
    for base in egl_bases() {
        let path = base.join("cache/prod/catalog-cache.json");
        let Ok(raw) = std::fs::read_to_string(path) else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let Some(items) = value.get("items").and_then(Value::as_object) else {
            continue;
        };
        for (id, entry) in items {
            let Some(title) = entry
                .get("item")
                .and_then(|item| item.get("title"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            titles.entry(id.clone()).or_insert_with(|| title.to_string());
        }
    }
    titles
}

fn manifest_size(installation_id: &str) -> Option<u64> {
    for base in egl_bases() {
        let path = base
            .join("cache/manifest-summaries")
            .join(format!("{installation_id}.json"));
        let Ok(raw) = std::fs::read_to_string(path) else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        if let Some(size) = value.get("installSize").and_then(Value::as_u64) {
            return Some(size);
        }
    }
    None
}

fn alias_title(value: &str) -> Option<String> {
    match normalize(value).as_str() {
        "sugar" | "rocketleague" => Some("Rocket League".into()),
        "fortnite" => Some("Fortnite".into()),
        _ => None,
    }
}

fn clean_title(value: &str) -> String {
    value
        .trim()
        .trim_end_matches(['®', '™', '©'])
        .trim()
        .to_string()
}
