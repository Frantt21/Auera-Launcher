use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use crate::config;
use crate::library::Library;
use crate::model::{Game, Platform, Source};

pub mod content;

pub const GAME_ID: &str = "minecraft";

const VERSION_MANIFEST: &str = "https://launchermeta.mojang.com/mc/game/version_manifest_v2.json";
const JAVA_RUNTIME_MANIFEST: &str =
    "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
const ASSET_BASE: &str = "https://resources.download.minecraft.net";
const LIBRARY_BASE: &str = "https://libraries.minecraft.net/";
const FABRIC_META: &str = "https://meta.fabricmc.net/v2";
const QUILT_META: &str = "https://meta.quiltmc.org/v3";
const FORGE_PROMOS: &str =
    "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";
const FORGE_MAVEN: &str = "https://maven.minecraftforge.net/net/minecraftforge/forge";
const NEOFORGE_MAVEN: &str =
    "https://maven.neoforged.net/releases/net/neoforged/neoforge";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MinecraftSettings {
    pub root: Option<PathBuf>,
    pub version: Option<String>,
    pub username: String,
    pub jvm_args: String,
    pub game_args: String,
    pub java: String,
    pub skin: Option<String>,
}

impl Default for MinecraftSettings {
    fn default() -> Self {
        Self {
            root: None,
            version: None,
            username: default_username(),
            jvm_args: String::new(),
            game_args: String::new(),
            java: String::new(),
            skin: None,
        }
    }
}

impl MinecraftSettings {
    fn path() -> PathBuf {
        config::data_dir().join("minecraft.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let _ = std::fs::create_dir_all(config::data_dir());
        if let Ok(raw) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(Self::path(), raw);
        }
    }

    pub fn root(&self) -> PathBuf {
        self.root.clone().unwrap_or_else(default_root)
    }

    pub fn java(&self) -> Option<PathBuf> {
        self.explicit_java().or_else(|| self.system_java())
    }

    fn explicit_java(&self) -> Option<PathBuf> {
        if self.java.trim().is_empty() {
            return None;
        }
        let path = expand_path(self.java.trim());
        path.is_file().then_some(path)
    }

    fn system_java(&self) -> Option<PathBuf> {
        if let Some(home) = std::env::var_os("JAVA_HOME") {
            let exe = if cfg!(windows) { "java.exe" } else { "java" };
            let path = PathBuf::from(home).join("bin").join(exe);
            if path.is_file() {
                return Some(path);
            }
        }
        which(if cfg!(windows) { "java.exe" } else { "java" })
    }

    pub fn java_for(
        &self,
        root: &Path,
        component: Option<&str>,
        major: Option<u32>,
    ) -> Option<PathBuf> {
        self.explicit_java()
            .or_else(|| runtime_java(root, component, major))
            .or_else(|| self.system_java())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct MinecraftStatus {
    pub root: String,
    pub root_exists: bool,
    pub java: Option<String>,
    pub settings: MinecraftSettings,
    pub versions: Vec<InstalledVersion>,
    pub selected: Option<String>,
    pub skins: Vec<content::SkinEntry>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct InstalledVersion {
    pub id: String,
    pub kind: String,
    pub loader: String,
    pub release_time: Option<String>,
    pub parent: Option<String>,
    pub has_jar: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CatalogEntry {
    pub id: String,
    pub label: String,
    pub game_version: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallProgress {
    pub stage: String,
    pub current: usize,
    pub total: usize,
    pub message: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct InstallRequest {
    pub kind: String,
    pub game_version: String,
    #[serde(default)]
    pub loader_version: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LogEntry {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub modified: u64,
    pub crash: bool,
}


fn runtime_java(root: &Path, component: Option<&str>, major: Option<u32>) -> Option<PathBuf> {
    let base = root.join("runtime");
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    let os_dirs: Vec<String> = if cfg!(windows) {
        vec![
            "windows-x64".into(),
            "windows-arm64".into(),
            "windows-x86".into(),
            "windows".into(),
        ]
    } else if cfg!(target_os = "macos") {
        vec!["mac-os-arm64".into(), "mac-os".into(), "macos".into()]
    } else {
        vec!["linux".into(), "linux-x64".into(), "linux-i386".into()]
    };
    let requested_component = component.filter(|value| !value.is_empty());
    if let Some(component) = requested_component {
        if let Some(path) = runtime_java_path(&base, component, &os_dirs, exe) {
            return Some(path);
        }
    }
    let candidates: Vec<(PathBuf, Option<u32>)> = fs::read_dir(&base)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
        .filter_map(|component| {
            let path = runtime_java_path(&base, &component, &os_dirs, exe)?;
            let major = java_major_of(&path);
            Some((path, major))
        })
        .collect();
    if let Some(major) = major {
        if let Some((path, _)) = candidates
            .iter()
            .find(|(_, candidate)| *candidate == Some(major))
        {
            return Some(path.clone());
        }
    }
    if requested_component.is_some() {
        return None;
    }
    candidates.into_iter().next().map(|(path, _)| path)
}

fn runtime_java_path(
    base: &Path,
    component: &str,
    os_dirs: &[String],
    exe: &str,
) -> Option<PathBuf> {
    for os_dir in os_dirs {
        let candidates = [
            base.join(component).join(os_dir).join(component).join("bin").join(exe),
            base.join(component).join(os_dir).join("bin").join(exe),
            base.join(component).join("bin").join(exe),
        ];
        if let Some(path) = candidates.into_iter().find(|path| path.is_file()) {
            return Some(path);
        }
    }
    None
}

fn java_major_of(java: &Path) -> Option<u32> {
    let release = java.parent()?.parent()?.join("release");
    let text = fs::read_to_string(release).ok()?;
    let line = text.lines().find(|line| line.starts_with("JAVA_VERSION="))?;
    let version = line.trim_start_matches("JAVA_VERSION=").trim_matches('"');
    let mut parts = version.split('.');
    let first = parts.next()?;
    if first == "1" {
        parts.next()?.parse().ok()
    } else {
        first.parse().ok()
    }
}

fn runtime_platform() -> Result<&'static str, String> {
    if cfg!(target_os = "windows") {
        return match std::env::consts::ARCH {
            "x86_64" => Ok("windows-x64"),
            "x86" => Ok("windows-x86"),
            "aarch64" => Ok("windows-arm64"),
            arch => Err(format!("Mojang no ofrece Java para Windows {arch}")),
        };
    }
    if cfg!(target_os = "macos") {
        return match std::env::consts::ARCH {
            "aarch64" => Ok("mac-os-arm64"),
            "x86_64" => Ok("mac-os"),
            arch => Err(format!("Mojang no ofrece Java para macOS {arch}")),
        };
    }
    if cfg!(target_os = "linux") {
        return match std::env::consts::ARCH {
            "x86_64" => Ok("linux"),
            "x86" => Ok("linux-i386"),
            arch => Err(format!("Mojang no ofrece Java para Linux {arch}")),
        };
    }
    Err("Mojang no ofrece Java para este sistema".into())
}

fn runtime_version_major(name: &str) -> Option<u32> {
    let digits: String = name
        .chars()
        .take_while(|character| character.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

fn runtime_preference(name: &str) -> usize {
    match name {
        "jre-legacy" => 0,
        "java-runtime-gamma" => 1,
        "java-runtime-delta" => 2,
        "java-runtime-epsilon" => 3,
        "java-runtime-beta" => 4,
        "java-runtime-alpha" => 5,
        _ => 10,
    }
}

fn pick_runtime_component(
    components: &HashMap<String, Vec<JavaRuntimeEntry>>,
    preferred: Option<&str>,
    major: Option<u32>,
) -> Result<String, String> {
    if let Some(preferred) = preferred {
        if components
            .get(preferred)
            .is_some_and(|entries| !entries.is_empty())
        {
            return Ok(preferred.to_string());
        }
    }
    if let Some(major) = major {
        let mut best: Option<(usize, &String)> = None;
        for (name, entries) in components {
            if entries.is_empty()
                || !entries
                    .iter()
                    .any(|entry| runtime_version_major(&entry.version.name) == Some(major))
            {
                continue;
            }
            let score = runtime_preference(name);
            if best.is_none_or(|(best_score, _)| score < best_score) {
                best = Some((score, name));
            }
        }
        if let Some((_, name)) = best {
            return Ok(name.clone());
        }
        return Err(format!(
            "No hay un runtime oficial de Java {major} para esta plataforma"
        ));
    }
    Err("No se pudo determinar qué versión de Java instalar".into())
}

pub fn status() -> MinecraftStatus {
    status_with_cache(None)
}

pub fn status_with_cache(cached: Option<Vec<InstalledVersion>>) -> MinecraftStatus {
    let settings = MinecraftSettings::load();
    let root = settings.root();
    let root_exists = root.is_dir();
    let versions = if root_exists {
        installed_versions(&root)
    } else {
        cached.unwrap_or_default()
    };
    let selected = settings
        .version
        .clone()
        .filter(|id| versions.iter().any(|v| &v.id == id))
        .or_else(|| versions.first().map(|v| v.id.clone()));
    let (component, major) = selected
        .as_deref()
        .and_then(|id| load_chain(&root, id).ok())
        .map(|chain| java_requirements(&chain))
        .unwrap_or((None, None));
    MinecraftStatus {
        root: root.to_string_lossy().to_string(),
        root_exists,
        java: settings
            .java_for(&root, component.as_deref(), major)
            .map(|path| path.to_string_lossy().to_string()),
        settings,
        versions,
        selected,
        skins: content::skins(),
    }
}

pub fn default_root() -> PathBuf {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    let mut candidates = Vec::new();
    if let Some(path) = std::env::var_os("MINECRAFT_HOME") {
        candidates.push(PathBuf::from(path));
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            candidates.push(PathBuf::from(appdata).join(".minecraft"));
        }
    }
    #[cfg(target_os = "macos")]
    candidates.push(home.join("Library/Application Support/minecraft"));
    candidates.push(home.join(".minecraft"));
    candidates.push(home.join(".var/app/com.mojang.Minecraft/.minecraft"));
    candidates.push(home.join(".var/app/io.mrarm.mcpelauncher/.minecraft"));
    candidates
        .iter()
        .find(|path| path.is_dir())
        .cloned()
        .unwrap_or_else(|| home.join(".minecraft"))
}

pub fn screenshots_dir() -> PathBuf {
    MinecraftSettings::load().root().join("screenshots")
}

fn default_username() -> String {
    let raw = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "Player".into());
    let name: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(16)
        .collect();
    if name.len() >= 3 {
        name
    } else {
        "Player".into()
    }
}

fn expand_path(value: &str) -> PathBuf {
    if let Some(rest) = value.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    PathBuf::from(value)
}

fn which(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(program);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn ensure_dir(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(|e| format!("No se pudo crear {}: {e}", path.display()))
}

fn ensure_minecraft_game(lib: &mut Library) {
    let settings = MinecraftSettings::load();
    let root = settings.root();
    let art = bundled_art();
    let existing = lib.games.iter_mut().find(|game| game.id == GAME_ID);
    if let Some(game) = existing {
        game.source = Source::Minecraft;
        game.title = "Minecraft".into();
        game.install_dir = root;
        game.platform = Platform::current();
        game.blocked = false;
        game.executable = None;
        if game.art.cover.is_none() {
            game.art.cover = art.clone();
        }
        if game.art.icon.is_none() {
            game.art.icon = art;
        }
    } else {
        if lib.deleted.contains_key(GAME_ID) {
            return;
        }
        let mut game = Game::new(
            GAME_ID.into(),
            "Minecraft".into(),
            Source::Minecraft,
            root,
        );
        game.platform = Platform::current();
        game.art.cover = art.clone();
        game.art.icon = art;
        lib.games.push(game);
    }
    lib.save();
}

fn bundled_art() -> Option<PathBuf> {
    let dir = config::art_dir();
    let path = dir.join("minecraft.png");
    if !path.is_file() {
        if ensure_dir(&dir).is_err() {
            return None;
        }
        if fs::write(&path, include_bytes!("../../assets/minecraft.png")).is_err() {
            return None;
        }
    }
    Some(path)
}

fn version_json_path(root: &Path, id: &str) -> PathBuf {
    root.join("versions").join(id).join(format!("{id}.json"))
}

fn installed_versions(root: &Path) -> Vec<InstalledVersion> {
    let dir = root.join("versions");
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        if !entry.path().is_dir() {
            continue;
        }
        let id = entry.file_name().to_string_lossy().to_string();
        let path = version_json_path(root, &id);
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<VersionJson>(&raw) else {
            continue;
        };
        if json.id.is_empty() && json.main_class.is_none() && json.inherits_from.is_none() {
            continue;
        }
        let id = if json.id.is_empty() { id } else { json.id.clone() };
        let jar = entry.path().join(format!("{id}.jar"));
        out.push(InstalledVersion {
            loader: infer_loader(&id, &json),
            kind: if json.kind.is_empty() {
                "release".into()
            } else {
                json.kind.clone()
            },
            release_time: json.release_time.clone(),
            parent: json.inherits_from.clone(),
            has_jar: jar.is_file(),
            id,
        });
    }
    out.sort_by(|a, b| {
        b.release_time
            .cmp(&a.release_time)
            .then_with(|| b.id.cmp(&a.id))
    });
    out
}

fn java_requirements(chain: &[VersionJson]) -> (Option<String>, Option<u32>) {
    let component = chain.iter().find_map(|json| {
        json.java_version
            .as_ref()
            .and_then(|java| java.component.clone())
    });
    let mut major = chain.iter().find_map(|json| {
        json.java_version
            .as_ref()
            .and_then(|java| java.major_version)
    });
    if major.is_none() && requires_legacy_java(chain) {
        major = Some(8);
    }
    (component, major)
}

fn requires_legacy_java(chain: &[VersionJson]) -> bool {
    chain
        .iter()
        .flat_map(|json| &json.libraries)
        .any(|lib| lib.name.starts_with("org.lwjgl.lwjgl:"))
}

fn infer_loader(id: &str, json: &VersionJson) -> String {
    let lower = id.to_ascii_lowercase();
    let main = json.main_class.as_deref().unwrap_or_default().to_ascii_lowercase();
    if lower.contains("neoforge") || main.contains("neoforge") {
        "neoforge".into()
    } else if lower.contains("forge") || main.contains("forge") {
        "forge".into()
    } else if lower.contains("fabric") || main.contains("fabric") {
        "fabric".into()
    } else if lower.contains("quilt") || main.contains("quilt") {
        "quilt".into()
    } else if json.inherits_from.is_some() {
        "custom".into()
    } else {
        "vanilla".into()
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct VersionJson {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    inherits_from: Option<String>,
    main_class: Option<String>,
    assets: Option<String>,
    asset_index: Option<AssetIndex>,
    downloads: VersionDownloads,
    libraries: Vec<LibraryJson>,
    arguments: Arguments,
    minecraft_arguments: Option<String>,
    java_version: Option<JavaVersion>,
    release_time: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct AssetIndex {
    id: String,
    url: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct VersionDownloads {
    client: Option<Artifact>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct JavaVersion {
    component: Option<String>,
    major_version: Option<u32>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct Arguments {
    game: Vec<ArgValue>,
    jvm: Vec<ArgValue>,
    #[serde(rename = "null")]
    root: Vec<ArgValue>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum ArgValue {
    Plain(String),
    Complex(ArgComplex),
}

#[derive(Debug, Clone, Deserialize)]
struct ArgComplex {
    value: ValueOrList,
    #[serde(default)]
    rules: Vec<Rule>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum ValueOrList {
    One(String),
    Many(Vec<String>),
}

impl ValueOrList {
    fn values(&self) -> Vec<String> {
        match self {
            Self::One(value) => vec![value.clone()],
            Self::Many(values) => values.clone(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct Rule {
    action: String,
    os: Option<OsRule>,
    features: Option<HashMap<String, bool>>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct OsRule {
    name: Option<String>,
    arch: Option<String>,
    version: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct LibraryJson {
    name: String,
    url: Option<String>,
    rules: Vec<Rule>,
    downloads: LibraryDownloads,
    natives: HashMap<String, String>,
    extract: Option<Extract>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct LibraryDownloads {
    artifact: Option<Artifact>,
    classifiers: HashMap<String, Artifact>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct Extract {
    exclude: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct Artifact {
    path: String,
    url: String,
    size: Option<u64>,
}

fn os_name() -> &'static str {
    match std::env::consts::OS {
        "macos" => "osx",
        other => other,
    }
}

fn os_arch() -> &'static str {
    std::env::consts::ARCH
}

fn rule_matches(rule: &Rule) -> bool {
    if let Some(os) = &rule.os {
        if let Some(name) = &os.name {
            if name != os_name() {
                return false;
            }
        }
        if let Some(arch) = &os.arch {
            if arch != os_arch() {
                return false;
            }
        }
        // Las reglas por versión de sistema son raras; se aceptan para no
        // bloquear librerías válidas en distribuciones no reconocidas.
        let _ = &os.version;
    }
    if let Some(features) = &rule.features {
        for (_feature, required) in features {
            let current = false; // demo, resolución personalizada y quick play
            if *required != current {
                return false;
            }
        }
    }
    true
}

fn rules_allow(rules: &[Rule]) -> bool {
    if rules.is_empty() {
        return true;
    }
    let mut allowed = false;
    for rule in rules {
        if !rule_matches(rule) {
            continue;
        }
        if rule.action == "allow" {
            allowed = true;
        } else if rule.action == "disallow" {
            return false;
        }
    }
    allowed
}

fn collect_args(args: &[ArgValue]) -> Vec<String> {
    let mut out = Vec::new();
    for arg in args {
        match arg {
            ArgValue::Plain(value) => out.push(value.clone()),
            ArgValue::Complex(value) => {
                if rules_allow(&value.rules) {
                    out.extend(value.value.values());
                }
            }
        }
    }
    out
}

fn gc_family(arg: &str) -> Option<&'static str> {
    match arg {
        "-XX:+UseG1GC" => Some("g1"),
        "-XX:+UseZGC" => Some("z"),
        "-XX:+UseShenandoahGC" => Some("shenandoah"),
        "-XX:+UseParallelGC" | "-XX:+UseParallelOldGC" => Some("parallel"),
        "-XX:+UseSerialGC" => Some("serial"),
        "-XX:+UseEpsilonGC" => Some("epsilon"),
        _ => None,
    }
}

fn gc_param_family(arg: &str) -> Option<&'static str> {
    if arg.starts_with("-XX:G1") {
        Some("g1")
    } else if arg.starts_with("-XX:Z") {
        Some("z")
    } else if arg.starts_with("-XX:Shenandoah") {
        Some("shenandoah")
    } else {
        None
    }
}

/// El JVM rechaza arrancar si hay más de un recolector de basura seleccionado
/// (por ejemplo G1GC y ZGC en el mismo perfil). Se conserva el último selector
/// y se quitan los parámetros del recolector descartado.
fn sanitize_gc_args(args: &mut Vec<String>) {
    let Some(selected) = args
        .iter()
        .rev()
        .find_map(|arg| gc_family(arg))
        .map(str::to_string)
    else {
        return;
    };
    args.retain(|arg| {
        if let Some(family) = gc_family(arg) {
            family == selected
        } else if let Some(family) = gc_param_family(arg) {
            family == selected
        } else {
            true
        }
    });
}

fn load_chain(root: &Path, id: &str) -> Result<Vec<VersionJson>, String> {
    let mut chain = Vec::new();
    let mut seen = HashSet::new();
    let mut current = id.to_string();
    loop {
        if !seen.insert(current.clone()) {
            return Err(format!("Dependencia circular de versiones en {current}"));
        }
        if chain.len() > 12 {
            return Err("Cadena de versiones demasiado larga".into());
        }
        let path = version_json_path(root, &current);
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("No se pudo leer {}: {e}", path.display()))?;
        let mut json: VersionJson =
            serde_json::from_str(&raw).map_err(|e| format!("JSON inválido en {path:?}: {e}"))?;
        if json.id.is_empty() {
            json.id = current.clone();
        }
        let parent = json.inherits_from.clone();
        chain.push(json);
        match parent {
            Some(parent) if !parent.is_empty() => current = parent,
            _ => break,
        }
    }
    Ok(chain)
}

fn maven_path(name: &str) -> Option<String> {
    let (coords, _extension) = name.split_once('@').unwrap_or((name, "jar"));
    let parts: Vec<&str> = coords.split(':').collect();
    if parts.len() < 3 {
        return None;
    }
    let group = parts[0].replace('.', "/");
    let artifact = parts[1];
    let version = parts[2];
    let classifier = parts.get(3).filter(|value| !value.is_empty());
    let mut file = format!("{artifact}-{version}");
    if let Some(classifier) = classifier {
        file.push('-');
        file.push_str(classifier);
    }
    file.push_str(".jar");
    Some(format!("{group}/{artifact}/{version}/{file}"))
}

fn artifact_relative(artifact: &Artifact, name: &str) -> Option<String> {
    if !artifact.path.is_empty() {
        return Some(artifact.path.clone());
    }
    if let Some(path) = maven_path(name) {
        return Some(path);
    }
    let url = artifact.url.split(['?', '#']).next().unwrap_or_default();
    for marker in ["/libraries/", "/maven2/", "/repository/"] {
        if let Some(index) = url.find(marker) {
            let path = &url[index + marker.len()..];
            if !path.is_empty() {
                return Some(path.to_string());
            }
        }
    }
    None
}

fn artifact_path(root: &Path, artifact: &Artifact, name: &str) -> PathBuf {
    artifact_relative(artifact, name)
        .map(|path| root.join("libraries").join(path))
        .unwrap_or_else(|| root.join("libraries").join("missing.jar"))
}

fn library_artifact(root: &Path, lib: &LibraryJson) -> Option<PathBuf> {
    if let Some(artifact) = &lib.downloads.artifact {
        return Some(artifact_path(root, artifact, &lib.name));
    }
    if !lib.downloads.classifiers.is_empty() {
        return None;
    }
    maven_path(&lib.name).map(|path| root.join("libraries").join(path))
}

fn native_classifier(lib: &LibraryJson) -> Option<String> {
    if let Some(classifier) = lib.natives.get(os_name()) {
        return Some(classifier.clone());
    }
    let arch = os_arch();
    let candidates = match os_name() {
        "linux" if arch == "aarch64" => vec![
            "natives-linux-arm64".to_string(),
            "natives-linux".to_string(),
        ],
        "linux" => vec!["natives-linux".to_string()],
        "windows" if arch == "aarch64" => vec![
            "natives-windows-arm64".to_string(),
            "natives-windows".to_string(),
        ],
        "windows" => vec!["natives-windows".to_string()],
        "osx" if arch == "aarch64" => vec![
            "natives-macos-arm64".to_string(),
            "natives-macos".to_string(),
        ],
        "osx" => vec!["natives-macos".to_string()],
        _ => Vec::new(),
    };
    candidates
        .into_iter()
        .find(|candidate| lib.downloads.classifiers.contains_key(candidate))
}

fn native_artifact(root: &Path, lib: &LibraryJson) -> Option<PathBuf> {
    let classifier = native_classifier(lib)?;
    let name = format!("{}:{}", lib.name, classifier);
    if let Some(artifact) = lib.downloads.classifiers.get(&classifier) {
        return Some(artifact_path(root, artifact, &name));
    }
    maven_path(&name).map(|path| root.join("libraries").join(path))
}

#[derive(Debug, Clone)]
struct ResolvedLibrary {
    artifact: Option<PathBuf>,
    native: Option<PathBuf>,
    exclude: Vec<String>,
    name: String,
}

#[derive(Debug)]
struct ResolvedVersion {
    id: String,
    main_class: String,
    kind: String,
    asset_index: Option<String>,
    java_major: Option<u32>,
    java_component: Option<String>,
    libraries: Vec<ResolvedLibrary>,
    jvm: Vec<String>,
    game: Vec<String>,
    client_jar: PathBuf,
    base_version: String,
}

fn resolve_version(root: &Path, id: &str) -> Result<ResolvedVersion, String> {
    let chain = load_chain(root, id)?;
    let mut main_class = None;
    let mut kind = None;
    let mut asset_index = None;
    let (java_component, java_major) = java_requirements(&chain);
    let mut client_jar = None;

    for json in &chain {
        if main_class.is_none() {
            main_class = json.main_class.clone();
        }
        if kind.is_none() {
            kind = Some(json.kind.clone());
        }
        if asset_index.is_none() {
            asset_index = json.asset_index.as_ref().map(|index| index.id.clone());
        }
        if client_jar.is_none() {
            let jar = root
                .join("versions")
                .join(&json.id)
                .join(format!("{}.jar", json.id));
            if jar.is_file() {
                client_jar = Some(jar);
            }
        }
    }

    let mut seen = HashSet::new();
    let mut libraries = Vec::new();
    for json in &chain {
        for lib in &json.libraries {
            if !rules_allow(&lib.rules) {
                continue;
            }
            if !seen.insert(lib.name.clone()) {
                continue;
            }
            let artifact = library_artifact(root, lib);
            let native = native_artifact(root, lib);
            if artifact.is_none() && native.is_none() {
                continue;
            }
            libraries.push(ResolvedLibrary {
                artifact,
                native,
                exclude: lib
                    .extract
                    .as_ref()
                    .map(|extract| extract.exclude.clone())
                    .unwrap_or_default(),
                name: lib.name.clone(),
            });
        }
    }

    let mut jvm = Vec::new();
    let mut game = Vec::new();
    for json in chain.iter().rev() {
        jvm.extend(collect_args(&json.arguments.root));
        jvm.extend(collect_args(&json.arguments.jvm));
        game.extend(collect_args(&json.arguments.game));
    }
    if game.is_empty() {
        if let Some(legacy) = chain
            .iter()
            .rev()
            .find_map(|json| json.minecraft_arguments.as_deref())
        {
            game.extend(legacy.split_whitespace().map(str::to_string));
        }
    }

    let client_jar = client_jar.ok_or_else(|| {
        format!("No se encontró el .jar del cliente para {id}; reinstala la versión")
    })?;

    let base_version = chain
        .last()
        .map(|json| json.id.clone())
        .unwrap_or_else(|| id.to_string());

    Ok(ResolvedVersion {
        id: id.to_string(),
        main_class: main_class.ok_or("La versión no define mainClass")?,
        kind: kind.unwrap_or_else(|| "release".into()),
        asset_index,
        java_major,
        java_component,
        libraries,
        jvm,
        game,
        client_jar,
        base_version,
    })
}

fn offline_uuid(username: &str) -> String {
    let digest = Md5::digest(format!("OfflinePlayer:{username}").as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest);
    bytes[6] = (bytes[6] & 0x0f) | 0x30;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15]
    )
}

fn split_extra(value: &str) -> Vec<String> {
    value.split_whitespace().map(str::to_string).collect()
}

fn is_env_name(key: &str) -> bool {
    let mut chars = key.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn split_extra_env(value: &str, env: &mut Vec<(String, String)>) -> Vec<String> {
    let mut args = Vec::new();
    for token in split_extra(value) {
        let assignment = token
            .split_once('=')
            .filter(|(key, _)| is_env_name(key));
        if let Some((key, value)) = assignment {
            if let Some(existing) = env.iter_mut().find(|(name, _)| name == key) {
                existing.1 = value.to_string();
            } else {
                env.push((key.to_string(), value.to_string()));
            }
        } else {
            args.push(token);
        }
    }
    args
}

fn replace_placeholders(value: &str, vars: &HashMap<&str, String>) -> String {
    let mut out = value.to_string();
    for (key, replacement) in vars {
        out = out.replace(&format!("${{{key}}}"), replacement);
    }
    // Cualquier marcador desconocido de perfiles personalizados no debe llegar
    // literal al juego.
    while let Some(start) = out.find("${") {
        let Some(end) = out[start..].find('}') else {
            break;
        };
        out.replace_range(start..start + end + 1, "");
    }
    out
}

pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
    pub log_path: PathBuf,
    pub version: String,
}

pub fn prepare(settings: &MinecraftSettings, version_id: &str) -> Result<Launch, String> {
    let root = settings.root();
    let resolved = resolve_version(&root, version_id).map_err(|error| {
        format!(
            "No se pudo cargar la versión {version_id}: {error}. Reinstálala desde Versiones."
        )
    })?;
    let java = settings
        .java_for(&root, resolved.java_component.as_deref(), resolved.java_major)
        .ok_or("No se encontró Java. Instala un JRE/JDK o indica su ruta en los ajustes de Minecraft.")?;
    let natives = root
        .join("versions")
        .join(version_id)
        .join("natives-auera");
    if natives.exists() {
        let _ = fs::remove_dir_all(&natives);
    }
    ensure_dir(&natives)?;
    for name in ["java", "jna", "lwjgl", "netty"] {
        ensure_dir(&natives.join(name))?;
    }
    let mut missing = Vec::new();
    for lib in &resolved.libraries {
        if let Some(native) = &lib.native {
            if native.is_file() {
                extract_natives(native, &natives, &lib.exclude)?;
            } else {
                missing.push(format!("{} (nativos)", lib.name));
            }
        }
        if let Some(artifact) = &lib.artifact {
            if !artifact.is_file() {
                missing.push(lib.name.clone());
            }
        }
    }
    if !resolved.client_jar.is_file() {
        missing.push(format!("{}.jar", resolved.id));
    }
    if !missing.is_empty() {
        let preview = missing
            .iter()
            .take(4)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        let extra = if missing.len() > 4 {
            format!(" y {} más", missing.len() - 4)
        } else {
            String::new()
        };
        return Err(format!(
            "Faltan {} archivo(s) de la versión {}: {preview}{extra}. Usa Reparar o reinstálala desde Versiones.",
            missing.len(),
            resolved.id
        ));
    }

    content::sync_skin(&root, &resolved.base_version, &resolved.client_jar, settings)?;

    let asset_index = resolved
        .asset_index
        .clone()
        .or_else(|| {
            let path = root.join("assets").join("indexes");
            fs::read_dir(path).ok().and_then(|entries| {
                entries
                    .flatten()
                    .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
                    .find_map(|name| name.strip_suffix(".json").map(str::to_string))
            })
        })
        .unwrap_or_else(|| "legacy".into());
    let index_path = root
        .join("assets")
        .join("indexes")
        .join(format!("{asset_index}.json"));
    if !index_path.is_file() && asset_index != "legacy" {
        return Err(format!(
            "Falta el índice de assets {asset_index}.json de {version_id}. Usa Reparar o reinstala desde Versiones."
        ));
    }

    let username = {
        let name: String = settings
            .username
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .take(16)
            .collect();
        if name.len() >= 3 {
            name
        } else {
            "Player".into()
        }
    };
    let uuid = offline_uuid(&username);
    let classpath = {
        let mut entries: Vec<String> = resolved
            .libraries
            .iter()
            .filter_map(|lib| lib.artifact.as_ref())
            .map(|path| path.to_string_lossy().to_string())
            .collect();
        entries.push(resolved.client_jar.to_string_lossy().to_string());
        entries.join(if cfg!(windows) { ";" } else { ":" })
    };
    let assets_root = root.join("assets");
    let mut vars = HashMap::new();
    vars.insert("auth_player_name", username.clone());
    vars.insert("version_name", resolved.id.clone());
    vars.insert("game_directory", root.to_string_lossy().to_string());
    vars.insert("assets_root", assets_root.to_string_lossy().to_string());
    vars.insert("game_assets", assets_root.join("virtual/legacy").to_string_lossy().to_string());
    vars.insert("assets_index_name", asset_index.clone());
    vars.insert("auth_uuid", uuid.clone());
    vars.insert("auth_access_token", "0".into());
    vars.insert("auth_session", "0".into());
    vars.insert("user_type", "legacy".into());
    vars.insert("version_type", resolved.kind.clone());
    vars.insert("clientid", "auera".into());
    vars.insert("auth_xuid", String::new());
    vars.insert("user_properties", "{}".into());
    vars.insert("natives_directory", natives.to_string_lossy().to_string());
    vars.insert("launcher_name", "Auera".into());
    vars.insert("launcher_version", env!("CARGO_PKG_VERSION").into());
    vars.insert("classpath", classpath.clone());
    vars.insert(
        "classpath_separator",
        if cfg!(windows) { ";" } else { ":" }.into(),
    );
    vars.insert("library_directory", root.join("libraries").to_string_lossy().to_string());
    vars.insert("resolution_width", "1280".into());
    vars.insert("resolution_height", "800".into());
    vars.insert("quickPlayPath", String::new());
    vars.insert("quickPlaySingleplayer", String::new());
    vars.insert("quickPlayMultiplayer", String::new());
    vars.insert("quickPlayRealms", String::new());

    let mut args = Vec::new();
    let mut env = Vec::new();
    for arg in resolved.jvm {
        let value = replace_placeholders(&arg, &vars);
        if !value.is_empty() {
            args.push(value);
        }
    }
    args.extend(split_extra_env(&settings.jvm_args, &mut env));
    sanitize_gc_args(&mut args);
    if !args
        .iter()
        .any(|arg| arg.starts_with("-Djava.library.path="))
    {
        args.push(format!("-Djava.library.path={}", natives.display()));
    }
    if !args
        .iter()
        .any(|arg| arg == "-cp" || arg == "-classpath")
    {
        args.push("-cp".into());
        args.push(classpath);
    }
    args.push(resolved.main_class.clone());
    for arg in resolved.game {
        args.push(replace_placeholders(&arg, &vars));
    }
    args.extend(split_extra_env(&settings.game_args, &mut env));

    ensure_dir(&root.join("logs"))?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    let log_path = root
        .join("logs")
        .join(format!("auera-{}-{stamp}.log", resolved.id.replace(['/', '\\'], "-")));
    Ok(Launch {
        program: java,
        args,
        env,
        cwd: root,
        log_path,
        version: resolved.id,
    })
}

pub fn spawn(launch: &Launch) -> Result<Child, String> {
    let log = File::create(&launch.log_path)
        .map_err(|e| format!("No se pudo crear el log {}: {e}", launch.log_path.display()))?;
    let log = Arc::new(std::sync::Mutex::new(log));
    let stdout_log = log.clone();
    let stderr_log = log.clone();
    let mut command = Command::new(&launch.program);
    command
        .args(&launch.args)
        .current_dir(&launch.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in &launch.env {
        command.env(key, value);
    }
    crate::process::hide_console(&mut command);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("No se pudo iniciar Java: {e}"))?;
    if let Some(mut stdout) = child.stdout.take() {
        std::thread::spawn(move || {
            let mut buffer = [0u8; 8192];
            while let Ok(read) = stdout.read(&mut buffer) {
                if read == 0 {
                    break;
                }
                if let Ok(mut file) = stdout_log.lock() {
                    let _ = file.write_all(&buffer[..read]);
                    let _ = file.flush();
                }
            }
        });
    }
    if let Some(mut stderr) = child.stderr.take() {
        std::thread::spawn(move || {
            let mut buffer = [0u8; 8192];
            while let Ok(read) = stderr.read(&mut buffer) {
                if read == 0 {
                    break;
                }
                if let Ok(mut file) = stderr_log.lock() {
                    let _ = file.write_all(&buffer[..read]);
                    let _ = file.flush();
                }
            }
        });
    }
    Ok(child)
}

fn extract_natives(jar: &Path, natives: &Path, exclude: &[String]) -> Result<(), String> {
    let file = File::open(jar).map_err(|e| format!("No se pudo abrir {}: {e}", jar.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| format!("No se pudo leer {}: {e}", jar.display()))?;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|e| format!("Entrada inválida en {}: {e}", jar.display()))?;
        if entry.is_dir() {
            continue;
        }
        let Some(name) = entry.enclosed_name() else {
            continue;
        };
        let name = name.to_string_lossy();
        if name.starts_with("META-INF/")
            || exclude
                .iter()
                .any(|prefix| name.starts_with(prefix.as_str()))
        {
            continue;
        }
        let dest = natives.join(name.as_ref());
        if let Some(parent) = dest.parent() {
            ensure_dir(parent)?;
        }
        let mut out = File::create(&dest)
            .map_err(|e| format!("No se pudo extraer {}: {e}", dest.display()))?;
        std::io::copy(&mut entry, &mut out)
            .map_err(|e| format!("No se pudo extraer {}: {e}", dest.display()))?;
    }
    Ok(())
}

// --- Descarga e instalación ---

fn client() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .user_agent(format!("Auera/{}", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(60))
        .build()
        .unwrap_or_else(|_| reqwest::blocking::Client::new())
}

fn fetch_json<T: for<'de> Deserialize<'de>>(url: &str) -> Result<T, String> {
    let response = client()
        .get(url)
        .send()
        .map_err(|e| format!("No se pudo conectar con {url}: {e}"))?
        .error_for_status()
        .map_err(|e| format!("Respuesta inválida de {url}: {e}"))?;
    response
        .json::<T>()
        .map_err(|e| format!("Respuesta inválida de {url}: {e}"))
}

fn download(url: &str, dest: &Path) -> Result<(), String> {
    if dest.is_file() {
        return Ok(());
    }
    if let Some(parent) = dest.parent() {
        ensure_dir(parent)?;
    }
    let response = client()
        .get(url)
        .send()
        .map_err(|e| format!("No se pudo descargar {url}: {e}"))?
        .error_for_status()
        .map_err(|e| format!("No se pudo descargar {url}: {e}"))?;
    let temp = dest.with_extension(format!(
        "{}.part",
        dest.extension().and_then(|e| e.to_str()).unwrap_or("tmp")
    ));
    let mut file = File::create(&temp)
        .map_err(|e| format!("No se pudo crear {}: {e}", temp.display()))?;
    let mut response = response;
    std::io::copy(&mut response, &mut file)
        .map_err(|e| format!("No se pudo guardar {}: {e}", dest.display()))?;
    file.flush().map_err(|e| e.to_string())?;
    drop(file);
    fs::rename(&temp, dest).map_err(|e| {
        format!(
            "No se pudo mover {} a {}: {e}",
            temp.display(),
            dest.display()
        )
    })?;
    Ok(())
}

fn emit_progress(app: &AppHandle, stage: &str, current: usize, total: usize, message: String) {
    let _ = app.emit(
        "minecraft-progress",
        InstallProgress {
            stage: stage.into(),
            current,
            total,
            message,
        },
    );
}

#[derive(Debug, Deserialize)]
struct Manifest {
    versions: Vec<ManifestVersion>,
}

#[derive(Debug, Deserialize)]
struct JavaRuntimeEntry {
    manifest: JavaRuntimeManifestRef,
    version: JavaRuntimeVersion,
}

#[derive(Debug, Deserialize)]
struct JavaRuntimeManifestRef {
    url: String,
}

#[derive(Debug, Deserialize)]
struct JavaRuntimeVersion {
    name: String,
}

#[derive(Debug, Deserialize)]
struct JavaRuntimeManifest {
    files: HashMap<String, JavaRuntimeFile>,
}

#[derive(Debug, Deserialize)]
struct JavaRuntimeFile {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    downloads: JavaRuntimeDownloads,
    target: Option<String>,
    #[serde(default)]
    executable: bool,
}

#[derive(Debug, Deserialize, Default)]
struct JavaRuntimeDownloads {
    raw: Option<JavaRuntimeDownload>,
}

#[derive(Debug, Deserialize)]
struct JavaRuntimeDownload {
    url: String,
}

#[derive(Debug, Clone, Deserialize)]
struct ManifestVersion {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    url: String,
}

#[derive(Debug, Deserialize)]
struct AssetIndexJson {
    #[serde(default)]
    objects: HashMap<String, AssetObject>,
}

#[derive(Debug, Deserialize)]
struct AssetObject {
    hash: String,
    #[serde(default)]
    size: u64,
}

fn manifest() -> Result<Manifest, String> {
    fetch_json(VERSION_MANIFEST)
}

pub fn catalog(kind: &str, game_version: &str) -> Result<Vec<CatalogEntry>, String> {
    match kind {
        "vanilla" => {
            let manifest = manifest()?;
            Ok(manifest
                .versions
                .into_iter()
                .map(|version| CatalogEntry {
                    id: version.id.clone(),
                    label: format!("{} ({})", version.id, version.kind),
                    game_version: Some(version.id),
                })
                .collect())
        }
        "fabric" | "quilt" => {
            if game_version.trim().is_empty() {
                return Err("Indica la versión de Minecraft".into());
            }
            let base = if kind == "fabric" {
                FABRIC_META
            } else {
                QUILT_META
            };
            let url = format!(
                "{base}/versions/loader/{}",
                percent_encoding::utf8_percent_encode(
                    game_version.trim(),
                    percent_encoding::NON_ALPHANUMERIC
                )
            );
            let entries: Vec<serde_json::Value> = fetch_json(&url)?;
            let mut out = Vec::new();
            for entry in entries {
                let version = entry
                    .get("loader")
                    .and_then(|loader| loader.get("version"))
                    .and_then(|value| value.as_str())
                    .unwrap_or_default();
                if version.is_empty() {
                    continue;
                }
                out.push(CatalogEntry {
                    id: version.into(),
                    label: version.into(),
                    game_version: Some(game_version.trim().into()),
                });
            }
            Ok(out)
        }
        "forge" => {
            if game_version.trim().is_empty() {
                return Err("Indica la versión de Minecraft".into());
            }
            #[derive(Deserialize)]
            struct Promos {
                promos: HashMap<String, String>,
            }
            let mut out = Vec::new();
            let mut seen = HashSet::new();
            if let Ok(promos) = fetch_json::<Promos>(FORGE_PROMOS) {
                for channel in ["recommended", "latest"] {
                    if let Some(version) = promos
                        .promos
                        .get(&format!("{}-{channel}", game_version.trim()))
                    {
                        if seen.insert(version.clone()) {
                            out.push(CatalogEntry {
                                id: version.clone(),
                                label: format!("{version} ({channel})"),
                                game_version: Some(game_version.trim().into()),
                            });
                        }
                    }
                }
            }
            if let Ok(xml) = client()
                .get(format!("{FORGE_MAVEN}/maven-metadata.xml"))
                .send()
                .and_then(|response| response.error_for_status())
                .and_then(|response| response.text())
            {
                let prefix = format!("{}-", game_version.trim());
                let mut versions = Vec::new();
                for chunk in xml.split("<version>").skip(1) {
                    let Some(version) = chunk.split("</version>").next() else {
                        continue;
                    };
                    if let Some(version) = version.trim().strip_prefix(&prefix) {
                        if !version.is_empty() {
                            versions.push(version.to_string());
                        }
                    }
                }
                versions.sort();
                versions.reverse();
                for version in versions {
                    if seen.insert(version.clone()) {
                        out.push(CatalogEntry {
                            id: version.clone(),
                            label: version,
                            game_version: Some(game_version.trim().into()),
                        });
                    }
                }
            }
            Ok(out)
        }
        "neoforge" => {
            let xml = client()
                .get(format!("{NEOFORGE_MAVEN}/maven-metadata.xml"))
                .send()
                .map_err(|e| format!("No se pudo conectar con NeoForge: {e}"))?
                .error_for_status()
                .map_err(|e| format!("Respuesta inválida de NeoForge: {e}"))?
                .text()
                .map_err(|e| e.to_string())?;
            let mut out = Vec::new();
            for chunk in xml.split("<version>").skip(1) {
                let Some(version) = chunk.split("</version>").next() else {
                    continue;
                };
                let version = version.trim();
                if !version.is_empty() {
                    out.push(CatalogEntry {
                        id: version.into(),
                        label: version.into(),
                        game_version: neoforge_game_version(version),
                    });
                }
            }
            out.reverse();
            out.sort_by_key(|entry| entry.id.contains("beta"));
            if !game_version.trim().is_empty() {
                out.retain(|entry| entry.game_version.as_deref() == Some(game_version.trim()));
            }
            Ok(out)
        }
        _ => Err(format!("Origen de versión no válido: {kind}")),
    }
}

pub fn install(app: &AppHandle, request: &InstallRequest) -> Result<(), String> {
    let settings = MinecraftSettings::load();
    let root = settings.root();
    ensure_dir(&root)?;
    match request.kind.as_str() {
        "vanilla" => {
            install_vanilla(app, &root, request.game_version.trim())?;
        }
        "fabric" | "quilt" => {
            install_loader(
                app,
                &root,
                &request.kind,
                request.game_version.trim(),
                request.loader_version.trim(),
            )?;
        }
        "forge" | "neoforge" => {
            install_installer(app, &root, request)?;
        }
        other => return Err(format!("Origen de versión no válido: {other}")),
    }
    emit_progress(app, "done", 1, 1, "Instalación completada".into());
    Ok(())
}

pub fn repair(app: &AppHandle) -> Result<(), String> {
    let settings = MinecraftSettings::load();
    let root = settings.root();
    let status = status();
    let version = status
        .selected
        .ok_or("No hay una versión de Minecraft instalada para reparar")?;
    ensure_dir(&root)?;
    emit_progress(app, "repair", 0, 1, format!("Reparando {version}"));
    download_version_chain(app, &root, &version)?;
    emit_progress(app, "done", 1, 1, format!("{version} reparada"));
    Ok(())
}

fn is_official_runtime(name: &str) -> bool {
    name == "jre-legacy" || name.starts_with("java-runtime-")
}

pub fn ensure_java(
    app: &AppHandle,
    settings: &MinecraftSettings,
    version_id: &str,
) -> Result<Option<PathBuf>, String> {
    if settings.explicit_java().is_some() {
        return Ok(None);
    }
    let root = settings.root();
    let chain = load_chain(&root, version_id)?;
    let (component, major) = java_requirements(&chain);
    if component.is_none() && major.is_none() {
        return Ok(None);
    }
    if let Some(java) = runtime_java(&root, component.as_deref(), major) {
        return Ok(Some(java));
    }
    if major.is_none() && !component.as_deref().is_some_and(is_official_runtime) {
        return Ok(None);
    }
    let platform = runtime_platform()?;
    let index: HashMap<String, HashMap<String, Vec<JavaRuntimeEntry>>> =
        fetch_json(JAVA_RUNTIME_MANIFEST)?;
    let components = index
        .get(platform)
        .ok_or_else(|| format!("No hay runtimes de Java para {platform}"))?;
    let component = pick_runtime_component(components, component.as_deref(), major)?;
    let entry = components
        .get(&component)
        .and_then(|entries| entries.first())
        .ok_or_else(|| format!("No hay un runtime oficial disponible para {component}"))?;
    install_runtime(app, &root, &component, platform, entry)?;
    runtime_java(&root, Some(&component), major)
        .map(Some)
        .ok_or_else(|| format!("Java se instaló pero no se encontró el ejecutable de {component}"))
}

fn install_runtime(
    app: &AppHandle,
    root: &Path,
    component: &str,
    platform: &str,
    entry: &JavaRuntimeEntry,
) -> Result<(), String> {
    if component.contains('/') || component.contains('\\') || component.contains("..") {
        return Err(format!("Nombre de runtime inválido: {component}"));
    }
    let manifest: JavaRuntimeManifest = fetch_json(&entry.manifest.url)?;
    let destination = root
        .join("runtime")
        .join(component)
        .join(platform)
        .join(component);
    if destination.exists() {
        fs::remove_dir_all(&destination)
            .map_err(|e| format!("No se pudo limpiar {}: {e}", destination.display()))?;
    }
    ensure_dir(&destination)?;
    let total = manifest
        .files
        .values()
        .filter(|file| file.kind == "file")
        .count();
    let mut current = 0;
    for (key, file) in &manifest.files {
        let path = runtime_path(&destination, key)?;
        match file.kind.as_str() {
            "directory" => ensure_dir(&path)?,
            "file" => {
                current += 1;
                emit_progress(
                    app,
                    "java",
                    current,
                    total,
                    format!("Java {} ({current}/{total})", entry.version.name),
                );
                let raw = file.downloads.raw.as_ref().ok_or_else(|| {
                    format!("El archivo Java {key} no tiene una descarga disponible")
                })?;
                download(&raw.url, &path)?;
                set_runtime_permissions(&path, file.executable)?;
            }
            "link" => {
                let target = file
                    .target
                    .as_deref()
                    .ok_or_else(|| format!("El enlace Java {key} no tiene destino"))?;
                if Path::new(target).is_absolute() {
                    return Err(format!("Enlace Java inválido: {target}"));
                }
                if let Some(parent) = path.parent() {
                    ensure_dir(parent)?;
                }
                create_runtime_link(target, &path)?;
            }
            other => return Err(format!("Tipo de archivo Java no soportado: {other}")),
        }
    }
    emit_progress(
        app,
        "java",
        total,
        total,
        format!("Java {} instalado", entry.version.name),
    );
    Ok(())
}

fn runtime_path(root: &Path, key: &str) -> Result<PathBuf, String> {
    let relative = Path::new(key);
    if relative.is_absolute()
        || relative.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(format!("Ruta de Java inválida: {key}"));
    }
    Ok(root.join(relative))
}

fn set_runtime_permissions(path: &Path, executable: bool) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if executable { 0o755 } else { 0o644 };
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
            .map_err(|e| format!("No se pudo ajustar {}: {e}", path.display()))?;
    }
    #[cfg(not(unix))]
    {
        let _ = (path, executable);
    }
    Ok(())
}

fn create_runtime_link(target: &str, path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, path)
            .map_err(|e| format!("No se pudo crear el enlace {}: {e}", path.display()))
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::{symlink_dir, symlink_file};
        let target_path = path.parent().unwrap_or_else(|| Path::new("")).join(target);
        let result = if target_path.is_dir() {
            symlink_dir(target, path)
        } else {
            symlink_file(target, path)
        };
        result.map_err(|e| format!("No se pudo crear el enlace {}: {e}", path.display()))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (target, path);
        Err("Los enlaces de Java no están soportados en este sistema".into())
    }
}

fn install_vanilla(app: &AppHandle, root: &Path, id: &str) -> Result<(), String> {
    if id.is_empty() {
        return Err("Indica la versión de Minecraft".into());
    }
    let manifest = manifest()?;
    let entry = manifest
        .versions
        .iter()
        .find(|version| version.id == id)
        .ok_or_else(|| format!("No existe la versión {id} en el manifiesto oficial"))?;
    let raw_version: serde_json::Value = fetch_json(&entry.url)?;
    let version: VersionJson = serde_json::from_value(raw_version.clone())
        .map_err(|e| format!("Metadatos inválidos de {id}: {e}"))?;
    let path = version_json_path(root, id);
    if !path.is_file() {
        if let Some(parent) = path.parent() {
            ensure_dir(parent)?;
        }
        emit_progress(app, "metadata", 0, 1, format!("Descargando metadatos de {id}"));
        let raw = serde_json::to_string_pretty(&raw_version).map_err(|e| e.to_string())?;
        fs::write(&path, raw).map_err(|e| format!("No se pudo guardar {path:?}: {e}"))?;
    }

    if let Some(client) = &version.downloads.client {
        let dest = root.join("versions").join(id).join(format!("{id}.jar"));
        if !dest.is_file() {
            emit_progress(app, "client", 0, 1, format!("Descargando cliente {id}"));
            download(&client.url, &dest)?;
        }
    }

    let chain = vec![version.clone()];
    let libraries = collect_library_downloads(root, &chain);
    let total = libraries.len();
    for (index, (artifact, url)) in libraries.into_iter().enumerate() {
        if !artifact.is_file() {
            emit_progress(
                app,
                "libraries",
                index,
                total,
                format!("Librería {}/{}", index + 1, total),
            );
            download(&url, &artifact)?;
        }
    }

    if let Some(index) = &version.asset_index {
        download_assets(app, root, index)?;
    }
    Ok(())
}

fn download_assets(app: &AppHandle, root: &Path, index: &AssetIndex) -> Result<(), String> {
    let index_path = root
        .join("assets")
        .join("indexes")
        .join(format!("{}.json", index.id));
    if !index_path.is_file() {
        emit_progress(app, "assets-index", 0, 1, "Descargando índice de assets".into());
        let url = index.url.clone().ok_or("El índice de assets no tiene URL")?;
        download(&url, &index_path)?;
    }
    let raw = fs::read_to_string(&index_path).map_err(|e| e.to_string())?;
    let assets: AssetIndexJson = serde_json::from_str(&raw)
        .map_err(|e| format!("Índice de assets inválido: {e}"))?;
    let objects: Vec<_> = assets.objects.into_values().collect();
    let total = objects.len();
    for (position, object) in objects.iter().enumerate() {
        if object.hash.len() < 2 {
            continue;
        }
        let prefix = &object.hash[..2];
        let dest = root.join("assets").join("objects").join(prefix).join(&object.hash);
        if dest.is_file() {
            continue;
        }
        if position % 20 == 0 {
            emit_progress(
                app,
                "assets",
                position,
                total,
                format!("Assets {}/{}", position + 1, total),
            );
        }
        let _ = object.size;
        download(&format!("{ASSET_BASE}/{prefix}/{}", object.hash), &dest)?;
    }
    Ok(())
}

fn version_ids(root: &Path) -> HashSet<String> {
    fs::read_dir(root.join("versions"))
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
        .collect()
}

fn download_version_chain(app: &AppHandle, root: &Path, id: &str) -> Result<(), String> {
    let chain = load_chain(root, id)?;
    for json in &chain {
        if let Some(client) = &json.downloads.client {
            let dest = root
                .join("versions")
                .join(&json.id)
                .join(format!("{}.jar", json.id));
            if !dest.is_file() {
                emit_progress(app, "client", 0, 1, format!("Descargando cliente {}", json.id));
                download(&client.url, &dest)?;
            }
        }
    }
    let libraries = collect_library_downloads(root, &chain);
    let total = libraries.len();
    for (position, (artifact, url)) in libraries.into_iter().enumerate() {
        if !artifact.is_file() {
            emit_progress(
                app,
                "libraries",
                position,
                total,
                format!("Librería {}/{}", position + 1, total),
            );
            download(&url, &artifact)?;
        }
    }
    if let Some(index) = chain.iter().find_map(|json| json.asset_index.as_ref()) {
        download_assets(app, root, index)?;
    }
    Ok(())
}

fn neoforge_game_version(loader: &str) -> Option<String> {
    let parts: Vec<&str> = loader.split('.').collect();
    if parts.len() < 2 {
        return None;
    }
    let major: u32 = parts[0].parse().ok()?;
    let minor: u32 = parts[1].parse().ok()?;
    if major >= 47 {
        Some("1.20.1".into())
    } else if major >= 26 {
        Some(format!("{major}.{minor}"))
    } else if minor == 0 {
        Some(format!("1.{major}"))
    } else {
        Some(format!("1.{major}.{minor}"))
    }
}

fn collect_library_downloads(root: &Path, chain: &[VersionJson]) -> Vec<(PathBuf, String)> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for json in chain {
        for lib in &json.libraries {
            if !rules_allow(&lib.rules) {
                continue;
            }
            if !seen.insert(lib.name.clone()) {
                continue;
            }
            if let Some(artifact) = &lib.downloads.artifact {
                out.push((artifact_path(root, artifact, &lib.name), artifact.url.clone()));
            } else if lib.downloads.classifiers.is_empty() {
                if let Some(path) = maven_path(&lib.name) {
                    let base = lib.url.clone().unwrap_or_else(|| LIBRARY_BASE.into());
                    out.push((root.join("libraries").join(path), format!("{base}{}", maven_relative(&lib.name))));
                }
            }
            if let Some(classifier) = native_classifier(lib) {
                let name = format!("{}:{}", lib.name, classifier);
                if let Some(artifact) = lib.downloads.classifiers.get(&classifier) {
                    out.push((artifact_path(root, artifact, &name), artifact.url.clone()));
                } else if let Some(path) = maven_path(&name) {
                    let base = lib.url.clone().unwrap_or_else(|| LIBRARY_BASE.into());
                    out.push((root.join("libraries").join(path), format!("{base}{}", maven_relative(&name))));
                }
            }
        }
    }
    out
}

fn maven_relative(name: &str) -> String {
    let (coords, _) = name.split_once('@').unwrap_or((name, "jar"));
    let parts: Vec<&str> = coords.split(':').collect();
    if parts.len() < 3 {
        return String::new();
    }
    let group = parts[0].replace('.', "/");
    let artifact = parts[1];
    let version = parts[2];
    let classifier = parts.get(3).filter(|value| !value.is_empty());
    let mut file = format!("{artifact}-{version}");
    if let Some(classifier) = classifier {
        file.push('-');
        file.push_str(classifier);
    }
    file.push_str(".jar");
    format!("{group}/{artifact}/{version}/{file}")
}

fn install_loader(
    app: &AppHandle,
    root: &Path,
    kind: &str,
    game_version: &str,
    loader_version: &str,
) -> Result<(), String> {
    if game_version.is_empty() {
        return Err("Indica la versión de Minecraft".into());
    }
    if !version_json_path(root, game_version).is_file()
        || !root
            .join("versions")
            .join(game_version)
            .join(format!("{game_version}.jar"))
            .is_file()
    {
        install_vanilla(app, root, game_version)?;
    }
    let base = if kind == "fabric" {
        FABRIC_META
    } else {
        QUILT_META
    };
    let loader = if loader_version.is_empty() {
        let url = format!("{base}/versions/loader/{game_version}");
        let entries: Vec<serde_json::Value> = fetch_json(&url)?;
        entries
            .iter()
            .find_map(|entry| {
                entry
                    .get("loader")
                    .and_then(|loader| loader.get("version"))
                    .and_then(|value| value.as_str())
                    .map(str::to_string)
            })
            .ok_or("No hay versiones del loader para esa versión de Minecraft")?
    } else {
        loader_version.to_string()
    };
    let url = format!("{base}/versions/loader/{game_version}/{loader}/profile/json");
    emit_progress(app, "profile", 0, 1, format!("Preparando {kind} {loader}"));
    let raw_profile: serde_json::Value = fetch_json(&url)?;
    let profile: VersionJson = serde_json::from_value(raw_profile.clone())
        .map_err(|e| format!("Perfil de {kind} inválido: {e}"))?;
    let version_id = if profile.id.is_empty() {
        format!("{kind}-loader-{loader}-{game_version}")
    } else {
        profile.id.clone()
    };
    let path = version_json_path(root, &version_id);
    if let Some(parent) = path.parent() {
        ensure_dir(parent)?;
    }
    let raw = serde_json::to_string_pretty(&raw_profile).map_err(|e| e.to_string())?;
    fs::write(&path, raw).map_err(|e| format!("No se pudo guardar {path:?}: {e}"))?;

    let libraries = collect_library_downloads(root, std::slice::from_ref(&profile));
    let total = libraries.len();
    for (index, (artifact, url)) in libraries.into_iter().enumerate() {
        if !artifact.is_file() {
            emit_progress(
                app,
                "libraries",
                index,
                total,
                format!("Librería {}/{}", index + 1, total),
            );
            download(&url, &artifact)?;
        }
    }
    Ok(())
}

fn install_installer(app: &AppHandle, root: &Path, request: &InstallRequest) -> Result<(), String> {
    let settings = MinecraftSettings::load();
    let java = settings
        .java_for(root, None, None)
        .ok_or("No se encontró Java para ejecutar el instalador")?;
    let (url, name, loader, base_version) = if request.kind == "forge" {
        if request.game_version.trim().is_empty() {
            return Err("Indica la versión de Minecraft".into());
        }
        let loader = if request.loader_version.trim().is_empty() {
            #[derive(Deserialize)]
            struct Promos {
                promos: HashMap<String, String>,
            }
            let promos: Promos = fetch_json(FORGE_PROMOS)?;
            promos
                .promos
                .get(&format!("{}-recommended", request.game_version.trim()))
                .or_else(|| {
                    promos
                        .promos
                        .get(&format!("{}-latest", request.game_version.trim()))
                })
                .cloned()
                .ok_or("No hay una versión de Forge para esa versión de Minecraft")?
        } else {
            request.loader_version.trim().to_string()
        };
        let base = request.game_version.trim().to_string();
        let full = format!("{base}-{loader}");
        (
            format!("{FORGE_MAVEN}/{full}/forge-{full}-installer.jar"),
            format!("forge-{full}-installer.jar"),
            loader,
            Some(base),
        )
    } else {
        if request.loader_version.trim().is_empty() {
            return Err("Indica la versión de NeoForge".into());
        }
        let loader = request.loader_version.trim().to_string();
        let base = if request.game_version.trim().is_empty() {
            neoforge_game_version(&loader)
        } else {
            Some(request.game_version.trim().to_string())
        };
        (
            format!("{NEOFORGE_MAVEN}/{loader}/neoforge-{loader}-installer.jar"),
            format!("neoforge-{loader}-installer.jar"),
            loader,
            base,
        )
    };

    if let Some(base) = base_version.as_deref() {
        install_vanilla(app, root, base)?;
    }

    let installer = root.join("auera").join("installers").join(&name);
    if !installer.is_file() {
        emit_progress(app, "installer", 0, 1, format!("Descargando {name}"));
        download(&url, &installer)?;
    }
    let profiles = root.join("launcher_profiles.json");
    if !profiles.is_file() {
        let _ = fs::write(&profiles, r#"{"profiles":{}}"#);
    }
    let before = version_ids(root);
    emit_progress(app, "installer", 0, 1, "Ejecutando instalador".into());
    let mut installer_command = Command::new(&java);
    installer_command
        .arg("-jar")
        .arg(&installer)
        .arg("--installClient")
        .arg(root)
        .current_dir(root);
    crate::process::hide_console(&mut installer_command);
    let output = installer_command
        .output()
        .map_err(|e| format!("No se pudo ejecutar el instalador: {e}"))?;
    let log = root.join("logs").join(format!("auera-{}-installer.log", request.kind));
    if let Some(parent) = log.parent() {
        let _ = ensure_dir(parent);
    }
    let mut text = String::new();
    text.push_str(&String::from_utf8_lossy(&output.stdout));
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    let _ = fs::write(&log, &text);
    if !output.status.success() {
        let tail: String = text.lines().rev().take(8).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
        return Err(format!("El instalador falló. Revisa {}.\n{tail}", log.display()));
    }

    let kind = request.kind.to_lowercase();
    let after = version_ids(root);
    let matches = |id: &str| {
        let lower = id.to_lowercase();
        lower.contains(&kind)
            && (request.loader_version.trim().is_empty()
                || lower.contains(&loader.to_lowercase()))
    };
    let mut created: Vec<String> = after.difference(&before).cloned().collect();
    created.sort();
    let mut candidates: Vec<String> = created.into_iter().filter(|id| matches(id)).collect();
    if candidates.is_empty() {
        candidates = after.iter().filter(|id| matches(id)).cloned().collect();
    }
    candidates.sort_by_key(|id| {
        fs::metadata(root.join("versions").join(id))
            .and_then(|meta| meta.modified())
            .ok()
    });
    let target = candidates
        .pop()
        .ok_or_else(|| format!("El instalador no creó un perfil de {} válido", request.kind))?;
    download_version_chain(app, root, &target)?;
    Ok(())
}

// --- Logs ---

pub fn logs(root: &Path) -> Vec<LogEntry> {
    let mut out = Vec::new();
    for (dir, crash) in [("logs", false), ("crash-reports", true)] {
        let path = root.join(dir);
        let Ok(entries) = fs::read_dir(&path) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if !crash && !name.starts_with("auera-") && name != "latest.log" {
                continue;
            }
            let meta = entry.metadata().ok();
            out.push(LogEntry {
                name,
                path: path.to_string_lossy().to_string(),
                size: meta.as_ref().map(|m| m.len()).unwrap_or(0),
                modified: meta
                    .and_then(|m| m.modified().ok())
                    .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0),
                crash,
            });
        }
    }
    out.sort_by(|a, b| b.modified.cmp(&a.modified));
    out
}

pub fn read_log(root: &Path, path: &str) -> Result<String, String> {
    let root = fs::canonicalize(root).map_err(|e| e.to_string())?;
    let path = fs::canonicalize(path).map_err(|e| format!("No se pudo abrir el log: {e}"))?;
    if !path.starts_with(&root) {
        return Err("El log no pertenece a la carpeta de Minecraft".into());
    }
    let mut file = File::open(&path).map_err(|e| e.to_string())?;
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let start = len.saturating_sub(256 * 1024);
    file.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    file.read_to_end(&mut raw).map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&raw).to_string())
}


pub fn remove_version(root: &Path, id: &str) -> Result<(), String> {
    let id = id.trim();
    if id.is_empty() || id.contains('/') || id.contains('\\') || id == "." || id == ".." {
        return Err("Versión no válida".into());
    }
    let versions = root.join("versions");
    let target = versions.join(id);
    let canonical_versions = fs::canonicalize(&versions).map_err(|e| e.to_string())?;
    let canonical_target = fs::canonicalize(&target).map_err(|e| e.to_string())?;
    if !canonical_target.starts_with(&canonical_versions) {
        return Err("La versión no pertenece a esta carpeta de Minecraft".into());
    }
    fs::remove_dir_all(&canonical_target).map_err(|e| format!("No se pudo borrar {id}: {e}"))?;
    Ok(())
}

pub fn game_entry(lib: &mut Library) {
    ensure_minecraft_game(lib);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_offline_es_estable() {
        assert_eq!(
            offline_uuid("Steve"),
            "5627dd98-e6be-3c21-b8a8-e92344183641"
        );
    }

    #[test]
    fn maven_path_con_classifier() {
        assert_eq!(
            maven_path("org.lwjgl:lwjgl:3.3.3:natives-linux").unwrap(),
            "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-linux.jar"
        );
    }

    #[test]
    fn reglas_por_sistema() {
        let linux = Rule {
            action: "allow".into(),
            os: Some(OsRule {
                name: Some("linux".into()),
                ..Default::default()
            }),
            features: None,
        };
        assert_eq!(rules_allow(&[linux]), cfg!(target_os = "linux"));
    }

    #[test]
    fn marcadores_desconocidos_no_llegan_al_juego() {
        let vars = HashMap::new();
        assert_eq!(
            replace_placeholders("--x ${unknown} --y", &vars),
            "--x  --y"
        );
    }

    #[test]
    fn infiere_java_8_para_lwjgl_antiguo() {
        let chain = vec![VersionJson {
            libraries: vec![LibraryJson {
                name: "org.lwjgl.lwjgl:lwjgl:2.9.4".into(),
                ..Default::default()
            }],
            ..Default::default()
        }];
        assert_eq!(java_requirements(&chain), (None, Some(8)));
    }

    #[test]
    fn elige_runtime_por_version_de_java() {
        let root = std::env::temp_dir().join(format!("auera-runtime-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let os_dir = if cfg!(windows) {
            "windows-x64"
        } else if cfg!(target_os = "macos") {
            "mac-os"
        } else {
            "linux"
        };
        let exe = if cfg!(windows) { "java.exe" } else { "java" };
        for (component, version) in [
            ("jre-legacy", "1.8.0_202"),
            ("java-runtime-epsilon", "25.0.5.1"),
        ] {
            let dir = root.join("runtime").join(component).join(os_dir).join(component);
            fs::create_dir_all(dir.join("bin")).unwrap();
            fs::write(dir.join("bin").join(exe), "").unwrap();
            fs::write(dir.join("release"), format!("JAVA_VERSION=\"{version}\"\n")).unwrap();
        }
        let legacy = root
            .join("runtime/jre-legacy")
            .join(os_dir)
            .join("jre-legacy/bin")
            .join(exe);
        let epsilon = root
            .join("runtime/java-runtime-epsilon")
            .join(os_dir)
            .join("java-runtime-epsilon/bin")
            .join(exe);
        assert_eq!(runtime_java(&root, None, Some(8)), Some(legacy.clone()));
        assert_eq!(runtime_java(&root, None, Some(25)), Some(epsilon.clone()));
        assert_eq!(runtime_java(&root, Some("jre-legacy"), Some(25)), Some(legacy));
        assert_eq!(runtime_java(&root, Some("missing"), Some(25)), Some(epsilon));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn elige_runtime_oficial_por_version() {
        let entry = |name: &str| JavaRuntimeEntry {
            manifest: JavaRuntimeManifestRef {
                url: "https://example.invalid/manifest.json".into(),
            },
            version: JavaRuntimeVersion {
                name: name.into(),
            },
        };
        let components = HashMap::from([
            ("java-runtime-alpha".to_string(), vec![entry("16.0.1")]),
            ("java-runtime-beta".to_string(), vec![entry("17.0.1")]),
            ("java-runtime-gamma".to_string(), vec![entry("17.0.8")]),
            ("java-runtime-delta".to_string(), vec![entry("21.0.3")]),
        ]);
        assert_eq!(
            pick_runtime_component(&components, None, Some(17)).unwrap(),
            "java-runtime-gamma"
        );
        assert_eq!(
            pick_runtime_component(&components, Some("java-runtime-beta"), Some(17)).unwrap(),
            "java-runtime-beta"
        );
        assert!(pick_runtime_component(&components, None, Some(8)).is_err());
    }

    #[test]
    fn rechaza_rutas_de_runtime_fuera_del_destino() {
        let root = Path::new("/tmp/auera-runtime-test");
        assert!(runtime_path(root, "../fuera").is_err());
        assert!(runtime_path(root, "/etc/passwd").is_err());
        assert_eq!(
            runtime_path(root, "bin/java").unwrap(),
            root.join("bin/java")
        );
    }

    #[test]
    fn nativos_antiguos_no_exigen_jar_principal() {
        let lib = LibraryJson {
            name: "net.java.jinput:jinput-platform:2.0.5".into(),
            downloads: LibraryDownloads {
                classifiers: HashMap::from([(
                    "natives-linux".into(),
                    Artifact {
                        path: "net/java/jinput/jinput-platform/2.0.5/jinput-platform-2.0.5-natives-linux.jar".into(),
                        url: "https://example.invalid/natives.jar".into(),
                        size: None,
                    },
                )]),
                ..Default::default()
            },
            natives: HashMap::from([("linux".into(), "natives-linux".into())]),
            ..Default::default()
        };
        let root = Path::new("/tmp/auera-lib-test");
        assert!(library_artifact(root, &lib).is_none());
        let chain = vec![VersionJson {
            libraries: vec![lib],
            ..Default::default()
        }];
        let downloads = collect_library_downloads(root, &chain);
        assert!(downloads
            .iter()
            .all(|(_, url)| !url.ends_with("jinput-platform-2.0.5.jar")));
    }

    #[test]
    fn conserva_un_solo_recolector_de_basura() {
        let mut args = vec![
            "-Xmx4G",
            "-XX:+UseZGC",
            "-XX:+UnlockExperimentalVMOptions",
            "-XX:+UseG1GC",
            "-XX:G1NewSizePercent=20",
            "-XX:MaxGCPauseMillis=50",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        sanitize_gc_args(&mut args);
        assert_eq!(
            args,
            vec![
                "-Xmx4G",
                "-XX:+UnlockExperimentalVMOptions",
                "-XX:+UseG1GC",
                "-XX:G1NewSizePercent=20",
                "-XX:MaxGCPauseMillis=50",
            ]
        );
    }

    #[test]
    fn argumentos_extra_extraen_variables_de_entorno() {
        let mut env = Vec::new();
        let args = split_extra_env(
            "-Xmx4G DRI_PRIME=1 --fullscreen -Dfoo=bar vblank_mode=0",
            &mut env,
        );
        assert_eq!(args, vec!["-Xmx4G", "--fullscreen", "-Dfoo=bar"]);
        assert_eq!(
            env,
            vec![
                ("DRI_PRIME".into(), "1".into()),
                ("vblank_mode".into(), "0".into()),
            ]
        );
        assert_eq!(split_extra_env("---junk=1", &mut env), vec!["---junk=1"]);
        assert_eq!(env.len(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn spawn_aplica_variables_de_entorno() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("auera-mc-env-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let script = dir.join("check.sh");
        fs::write(&script, "#!/bin/sh\nprintf '%s' \"$DRI_PRIME\" > env.txt\n").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let launch = Launch {
            program: script,
            args: Vec::new(),
            env: vec![("DRI_PRIME".into(), "1".into())],
            cwd: dir.clone(),
            log_path: dir.join("log.txt"),
            version: "test".into(),
        };
        let mut child = spawn(&launch).unwrap();
        assert!(child.wait().unwrap().success());
        assert_eq!(fs::read_to_string(dir.join("env.txt")).unwrap(), "1");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn lista_versiones_ignora_json_sin_perfil() {
        let root = std::env::temp_dir().join(format!("auera-mc-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("versions/1.0")).unwrap();
        fs::write(
            root.join("versions/1.0/1.0.json"),
            r#"{"id":"1.0","mainClass":"Main","type":"release"}"#,
        )
        .unwrap();
        fs::create_dir_all(root.join("versions/extra")).unwrap();
        fs::write(root.join("versions/extra/extra.json"), r#"{"id":null}"#).unwrap();
        let versions = installed_versions(&root);
        assert_eq!(versions.len(), 1);
        assert_eq!(versions[0].id, "1.0");
        let _ = fs::remove_dir_all(root);
    }
}
