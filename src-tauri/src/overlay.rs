use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime};

use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use image::{imageops::FilterType, Rgba, RgbaImage};

use crate::config;
use crate::model::Game;
use crate::overlay_metrics::{ResourceSampler, ResourceUsage};

const HUD_TTL_MS: u32 = 2200;
const HUD_REFRESH: Duration = Duration::from_millis(500);
const HUD_KEEPALIVE: Duration = Duration::from_millis(1000);
const HUD_RADIUS: f32 = 18.0;
const TOAST_RADIUS: f32 = 14.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HudStyle {
    Glass,
    Solid,
    Outline,
    Minimal,
}

impl HudStyle {
    fn from_name(name: &str) -> Self {
        match name {
            "solid" => Self::Solid,
            "outline" => Self::Outline,
            "minimal" => Self::Minimal,
            _ => Self::Glass,
        }
    }

    fn from_toast_name(name: &str) -> Self {
        match name {
            "solid" => Self::Solid,
            "outline" => Self::Outline,
            _ => Self::Glass,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Anchor {
    TopLeft,
    TopCenter,
    TopRight,
    MiddleLeft,
    Center,
    MiddleRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl Anchor {
    fn from_name(name: &str) -> Self {
        match name {
            "top_center" => Self::TopCenter,
            "top_right" => Self::TopRight,
            "middle_left" => Self::MiddleLeft,
            "center" => Self::Center,
            "middle_right" => Self::MiddleRight,
            "bottom_left" => Self::BottomLeft,
            "bottom_center" => Self::BottomCenter,
            "bottom_right" => Self::BottomRight,
            _ => Self::TopLeft,
        }
    }

    fn index(self) -> u8 {
        match self {
            Self::TopLeft => 0,
            Self::TopCenter => 1,
            Self::TopRight => 2,
            Self::MiddleLeft => 3,
            Self::Center => 4,
            Self::MiddleRight => 5,
            Self::BottomLeft => 6,
            Self::BottomCenter => 7,
            Self::BottomRight => 8,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HudLayout {
    Default,
    Row,
    Column,
}

impl HudLayout {
    fn from_name(name: &str) -> Self {
        match name {
            "row" => Self::Row,
            "column" => Self::Column,
            _ => Self::Default,
        }
    }
}

const MAGIC: u32 = 0x5245_5541;
const VERSION: u32 = 3;
const WIDTH: f32 = 360.0;
const HEIGHT: f32 = 60.0;

pub struct LayerConfig {
    pub dir: PathBuf,
    pub socket: PathBuf,
    pub gl_library: PathBuf,
    /// Base de los archivos donde las capas escriben los FPS medidos.
    pub stats: PathBuf,
    /// Capa que se inyecta en el juego (Vulkan en Linux, DirectX en Windows).
    pub library: PathBuf,
}

pub fn prepare(app: &tauri::AppHandle, game_id: &str) -> Result<LayerConfig, String> {
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = (app, game_id);
        return Err("El overlay de capturas no está disponible en este sistema".into());
    }

    #[cfg(target_os = "windows")]
    {
        let library = dx_layer_library(app)?;
        let dir = config::data_dir().join("overlay");
        std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
        let runtime = dir.join("auera_overlay_dx.dll");
        if std::fs::canonicalize(&library).ok() != std::fs::canonicalize(&runtime).ok() {
            std::fs::copy(&library, &runtime).map_err(|error| {
                format!("No se pudo preparar {}: {error}", runtime.display())
            })?;
        }
        let listener = std::net::TcpListener::bind("127.0.0.1:0")
            .map_err(|error| format!("No se pudo abrir el puerto del overlay: {error}"))?;
        let address = listener.local_addr().map_err(|error| error.to_string())?;
        drop(listener);
        let log = dir.join("auera-overlay.log");
        let stats = dir.join(format!("stats-{}", safe_id(game_id)));
        let session = format!(
            "socket={address}\nlog={}\nstats={}\n",
            log.to_string_lossy(),
            stats.to_string_lossy()
        );
        std::fs::write(dir.join("session.txt"), session)
            .map_err(|error| error.to_string())?;
        Ok(LayerConfig {
            dir,
            socket: PathBuf::from(address.to_string()),
            gl_library: PathBuf::new(),
            stats,
            library: runtime,
        })
    }

    #[cfg(target_os = "linux")]
    {
        let library = layer_library(app)?;
        let gl_library = gl_layer_library(app)?;
        let dir = config::data_dir().join("overlay");
        std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
        let runtime = dir.join("libauera_overlay_layer.so");
        if std::fs::canonicalize(&library).ok() != std::fs::canonicalize(&runtime).ok() {
            std::fs::copy(&library, &runtime).map_err(|error| {
                format!("No se pudo preparar {}: {error}", runtime.display())
            })?;
        }
        let gl_runtime = dir.join("libauera_overlay_gl.so");
        if std::fs::canonicalize(&gl_library).ok() != std::fs::canonicalize(&gl_runtime).ok() {
            std::fs::copy(&gl_library, &gl_runtime).map_err(|error| {
                format!("No se pudo preparar {}: {error}", gl_runtime.display())
            })?;
        }
        let manifest = serde_json::json!({
            "file_format_version": "1.0.0",
            "layer": {
                "name": "VK_LAYER_AUERA_overlay",
                "type": "GLOBAL",
                "api_version": "1.3.0",
                "library_path": runtime.to_string_lossy(),
                "implementation_version": "1",
                "description": "Auera screenshot notifications",
                "functions": {
                    "vkNegotiateLoaderLayerInterfaceVersion":
                        "vkNegotiateLoaderLayerInterfaceVersion"
                },
                "enable_environment": { "AUERA_OVERLAY": "1" },
                "disable_environment": { "DISABLE_AUERA_OVERLAY": "1" }
            }
        });
        std::fs::write(
            dir.join("auera_overlay.json"),
            serde_json::to_vec_pretty(&manifest).map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;

        let socket = std::env::temp_dir().join(format!(
            "auera-overlay-{}-{}.sock",
            std::process::id(),
            safe_id(game_id)
        ));
        let _ = std::fs::remove_file(&socket);
        let stats = dir.join(format!("stats-{}", safe_id(game_id)));
        for suffix in ["", ".gl", ".vk", ".dx"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", stats.display()));
        }
        Ok(LayerConfig {
            dir,
            socket,
            gl_library: gl_runtime,
            stats,
            library: runtime,
        })
    }
}

#[cfg(target_os = "linux")]
fn layer_library(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;

    if let Some(path) = std::env::var_os("AUERA_OVERLAY_LAYER").map(PathBuf::from) {
        if path.is_file() {
            return Ok(path);
        }
    }

    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut candidates = Vec::new();
    if cfg!(debug_assertions) {
        candidates.push(manifest.join("overlay-layer/target/debug/libauera_overlay_layer.so"));
        candidates.push(manifest.join("overlay-layer/target/release/libauera_overlay_layer.so"));
    } else {
        candidates.push(manifest.join("overlay-layer/target/release/libauera_overlay_layer.so"));
        candidates.push(manifest.join("overlay-layer/target/debug/libauera_overlay_layer.so"));
    }
    if let Ok(resources) = app.path().resource_dir() {
        candidates.push(resources.join("overlay-layer/libauera_overlay_layer.so"));
        candidates.push(resources.join("libauera_overlay_layer.so"));
    }
    for candidate in candidates {
        if candidate.is_file() {
            return std::fs::canonicalize(candidate).map_err(|error| error.to_string());
        }
    }
    Err("No se encontró libauera_overlay_layer.so; compila src-tauri/overlay-layer".into())
}

#[cfg(target_os = "linux")]
fn gl_layer_library(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;

    if let Some(path) = std::env::var_os("AUERA_OVERLAY_GL_LAYER").map(PathBuf::from) {
        if path.is_file() {
            return Ok(path);
        }
    }

    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut candidates = Vec::new();
    if cfg!(debug_assertions) {
        candidates.push(manifest.join("overlay-gl/target/debug/libauera_overlay_gl.so"));
        candidates.push(manifest.join("overlay-gl/target/release/libauera_overlay_gl.so"));
    } else {
        candidates.push(manifest.join("overlay-gl/target/release/libauera_overlay_gl.so"));
        candidates.push(manifest.join("overlay-gl/target/debug/libauera_overlay_gl.so"));
    }
    if let Ok(resources) = app.path().resource_dir() {
        candidates.push(resources.join("overlay-layer/libauera_overlay_gl.so"));
        candidates.push(resources.join("libauera_overlay_gl.so"));
    }
    for candidate in candidates {
        if candidate.is_file() {
            return std::fs::canonicalize(candidate).map_err(|error| error.to_string());
        }
    }
    Err("No se encontró libauera_overlay_gl.so; compila src-tauri/overlay-gl".into())
}

#[cfg(target_os = "windows")]
fn dx_layer_library(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;

    if let Some(path) = std::env::var_os("AUERA_OVERLAY_DX_DLL").map(PathBuf::from) {
        if path.is_file() {
            return Ok(path);
        }
    }

    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut candidates = Vec::new();
    if cfg!(debug_assertions) {
        candidates.push(manifest.join("overlay-dx/target/debug/auera_overlay_dx.dll"));
        candidates.push(manifest.join("overlay-dx/target/release/auera_overlay_dx.dll"));
    } else {
        candidates.push(manifest.join("overlay-dx/target/release/auera_overlay_dx.dll"));
        candidates.push(manifest.join("overlay-dx/target/debug/auera_overlay_dx.dll"));
    }
    if let Ok(resources) = app.path().resource_dir() {
        candidates.push(resources.join("overlay-dx/auera_overlay_dx.dll"));
        candidates.push(resources.join("auera_overlay_dx.dll"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            candidates.push(parent.join("overlay-dx/auera_overlay_dx.dll"));
            candidates.push(parent.join("auera_overlay_dx.dll"));
        }
    }
    for candidate in candidates {
        if candidate.is_file() {
            return std::fs::canonicalize(candidate).map_err(|error| error.to_string());
        }
    }
    Err("No se encontró auera_overlay_dx.dll; compila src-tauri/overlay-dx".into())
}

#[cfg(target_os = "windows")]
pub fn inject(pid: u32, library: &Path) -> Result<(), String> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    use windows::core::{BOOL, PCSTR};
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Diagnostics::Debug::WriteProcessMemory;
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::Win32::System::Memory::{
        VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
    };
    use windows::Win32::System::Threading::{
        CreateRemoteThread, GetExitCodeThread, IsWow64Process, OpenProcess, WaitForSingleObject,
        LPTHREAD_START_ROUTINE, PROCESS_CREATE_THREAD, PROCESS_QUERY_INFORMATION,
        PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE,
    };

    if !cfg!(target_pointer_width = "64") {
        return Err("La capa DirectX requiere Auera de 64 bits".into());
    }
    let wide: Vec<u16> = library
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    if wide.len() <= 1 {
        return Err("Ruta de la capa DirectX vacía".into());
    }
    let access = PROCESS_CREATE_THREAD
        | PROCESS_VM_OPERATION
        | PROCESS_VM_WRITE
        | PROCESS_VM_READ
        | PROCESS_QUERY_INFORMATION;
    let process = unsafe { OpenProcess(access, false, pid) }
        .map_err(|error| format!("OpenProcess({pid}): {error}"))?;

    let result = (|| -> Result<(), String> {
        let mut wow64 = BOOL(0);
        unsafe {
            let _ = IsWow64Process(process, &mut wow64);
        }
        if wow64.as_bool() {
            return Err("Juego de 32 bits; se usará la notificación normal".into());
        }
        let bytes = wide.len() * std::mem::size_of::<u16>();
        let remote = unsafe {
            VirtualAllocEx(
                process,
                None,
                bytes,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            )
        };
        if remote.is_null() {
            return Err("VirtualAllocEx falló".into());
        }
        let cleanup = |process, remote| unsafe {
            let _ = VirtualFreeEx(process, remote, 0, MEM_RELEASE);
        };
        if let Err(error) = unsafe {
            WriteProcessMemory(process, remote, wide.as_ptr() as *const c_void, bytes, None)
        } {
            cleanup(process, remote);
            return Err(format!("WriteProcessMemory: {error}"));
        }
        let kernel = match unsafe { GetModuleHandleW(windows::core::w!("kernel32.dll")) } {
            Ok(handle) => handle,
            Err(error) => {
                cleanup(process, remote);
                return Err(format!("kernel32: {error}"));
            }
        };
        let load_library = unsafe { GetProcAddress(kernel, PCSTR(b"LoadLibraryW\0".as_ptr())) };
        let Some(load_library) = load_library else {
            cleanup(process, remote);
            return Err("LoadLibraryW no encontrada".into());
        };
        let start: LPTHREAD_START_ROUTINE = Some(unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn(*mut c_void) -> u32>(load_library)
        });
        let thread = match unsafe {
            CreateRemoteThread(
                process,
                None,
                0,
                start,
                Some(remote as *const c_void),
                0,
                None,
            )
        } {
            Ok(handle) => handle,
            Err(error) => {
                cleanup(process, remote);
                return Err(format!("CreateRemoteThread: {error}"));
            }
        };
        let wait = unsafe { WaitForSingleObject(thread, 5000) };
        let mut exit_code = 0u32;
        if wait == WAIT_OBJECT_0 {
            unsafe {
                let _ = GetExitCodeThread(thread, &mut exit_code);
            }
        }
        unsafe {
            let _ = CloseHandle(thread);
        }
        cleanup(process, remote);
        if wait != WAIT_OBJECT_0 {
            return Err("LoadLibraryW no terminó a tiempo".into());
        }
        if exit_code == 0 {
            return Err("LoadLibraryW falló en el juego".into());
        }
        Ok(())
    })();
    unsafe {
        let _ = CloseHandle(process);
    }
    result
}

struct ActiveToast {
    image: RgbaImage,
    expires: Instant,
    seq: u64,
}

struct HudState {
    toast: Option<ActiveToast>,
    toast_seq: u64,
    fps: Option<u32>,
    usage: Option<ResourceUsage>,
}

#[derive(Default)]
struct SentPanel {
    key: Option<String>,
    at: Option<Instant>,
}

#[derive(Default)]
struct SentState {
    toast: SentPanel,
    hud: SentPanel,
}

#[derive(Clone, Copy)]
struct SessionSettings {
    show_fps: bool,
    show_resources: bool,
    style: HudStyle,
    toast_style: HudStyle,
    toast_duration_ms: u32,
    layout: HudLayout,
    toast_anchor: Anchor,
    hud_anchor: Anchor,
}

impl SessionSettings {
    fn from_config(cfg: &config::Config) -> Self {
        Self {
            show_fps: cfg.overlay_fps,
            show_resources: cfg.overlay_resources,
            style: HudStyle::from_name(&cfg.overlay_style),
            toast_style: HudStyle::from_toast_name(&cfg.overlay_toast_style),
            toast_duration_ms: config::overlay_toast_duration_ms(cfg),
            layout: HudLayout::from_name(&cfg.overlay_layout),
            toast_anchor: Anchor::from_name(&cfg.overlay_toast_position),
            hud_anchor: Anchor::from_name(&cfg.overlay_hud_position),
        }
    }
}

struct SharedSession {
    socket: PathBuf,
    scale: f32,
    stats: Option<PathBuf>,
    settings: Mutex<SessionSettings>,
    state: Mutex<HudState>,
    sent: Mutex<SentState>,
    stop: AtomicBool,
    wake: Condvar,
}

/// Supervisa el HUD dentro del juego: muestrea recursos, lee los FPS que
/// escriben las capas nativas y envía a la capa una imagen compuesta con el
/// toast activo y el propio HUD.
pub struct OverlaySession {
    shared: Arc<SharedSession>,
}

impl OverlaySession {
    pub fn start(
        socket: PathBuf,
        scale: f32,
        stats: PathBuf,
        cfg: &config::Config,
        game: Game,
        pid: Option<u32>,
    ) -> Arc<Self> {
        let scale = scale.clamp(1.0, 3.0);
        let shared = Arc::new(SharedSession {
            socket,
            scale,
            stats: Some(stats),
            settings: Mutex::new(SessionSettings::from_config(cfg)),
            state: Mutex::new(HudState {
                toast: None,
                toast_seq: 0,
                fps: None,
                usage: None,
            }),
            sent: Mutex::new(SentState::default()),
            stop: AtomicBool::new(false),
            wake: Condvar::new(),
        });
        let weak = Arc::downgrade(&shared);
        std::thread::spawn(move || run_session(weak, game, pid));
        Arc::new(Self { shared })
    }

    pub fn update_settings(&self, cfg: &config::Config) -> Result<(), String> {
        {
            let mut settings = self
                .shared
                .settings
                .lock()
                .map_err(|_| "ajustes del overlay bloqueados")?;
            *settings = SessionSettings::from_config(cfg);
        }
        if let Ok(mut sent) = self.shared.sent.lock() {
            sent.toast.key = None;
            sent.hud.key = None;
        }
        self.shared.wake.notify_all();
        flush_session(&self.shared, false)
    }

    pub fn notify(&self, title: &str, message: &str, image: Option<&Path>) -> Result<(), String> {
        let settings = *self
            .shared
            .settings
            .lock()
            .map_err(|_| "ajustes del overlay bloqueados")?;
        let blur = cfg!(target_os = "linux") && settings.toast_style == HudStyle::Glass;
        let rendered = toast_image(
            title,
            message,
            image,
            self.shared.scale,
            settings.toast_style,
            blur,
        )?;
        let seq = {
            let mut state = self.shared.state.lock().map_err(|_| "estado del overlay bloqueado")?;
            state.toast_seq += 1;
            let seq = state.toast_seq;
            state.toast = Some(ActiveToast {
                image: rendered,
                expires: Instant::now() + Duration::from_millis(settings.toast_duration_ms as u64),
                seq,
            });
            seq
        };
        let result = flush_session(&self.shared, true);
        if result.is_err() {
            if let Ok(mut state) = self.shared.state.lock() {
                if state.toast.as_ref().map(|toast| toast.seq) == Some(seq) {
                    state.toast = None;
                }
            }
        }
        result
    }
}

impl Drop for OverlaySession {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.wake.notify_all();
    }
}

fn run_session(weak: Weak<SharedSession>, game: Game, pid: Option<u32>) {
    let mut sampler = ResourceSampler::new();
    let mut last_error = String::new();
    while let Some(shared) = weak.upgrade() {
        if shared.stop.load(Ordering::SeqCst) {
            break;
        }
        let settings = match shared.settings.lock() {
            Ok(settings) => *settings,
            Err(_) => break,
        };
        let fps = if settings.show_fps {
            shared.stats.as_deref().and_then(read_fps)
        } else {
            None
        };
        let usage = if settings.show_resources {
            sampler.sample(&game, pid)
        } else {
            None
        };
        {
            let Ok(mut state) = shared.state.lock() else {
                break;
            };
            if state
                .toast
                .as_ref()
                .map(|toast| toast.expires <= Instant::now())
                .unwrap_or(false)
            {
                state.toast = None;
            }
            state.fps = fps;
            state.usage = usage;
        }
        if let Err(error) = flush_session(&shared, false) {
            if error != last_error {
                last_error = error;
            }
        } else {
            last_error.clear();
        }
        let Ok(state) = shared.state.lock() else {
            break;
        };
        let guard = shared
            .wake
            .wait_timeout(state, HUD_REFRESH)
            .ok()
            .map(|(guard, _)| guard);
        drop(guard);
    }
}

fn flush_session(shared: &SharedSession, force: bool) -> Result<(), String> {
    let settings = *shared
        .settings
        .lock()
        .map_err(|_| "ajustes del overlay bloqueados")?;
    let Ok(mut sent) = shared.sent.lock() else {
        return Err("estado de envío bloqueado".into());
    };
    let (toast_payload, hud_payload) = {
        let Ok(state) = shared.state.lock() else {
            return Err("estado del HUD bloqueado".into());
        };
        let now = Instant::now();
        let toast = state
            .toast
            .as_ref()
            .filter(|toast| toast.expires > now)
            .map(|toast| {
                let remaining_ms = toast
                    .expires
                    .saturating_duration_since(now)
                    .as_millis()
                    .clamp(500, u32::MAX as u128) as u32;
                (toast.image.clone(), toast.seq, remaining_ms)
            });
        let lines = hud_lines(
            settings.show_fps,
            state.fps,
            settings.show_resources,
            state.usage,
            settings.layout,
        );
        let hud_blur = cfg!(target_os = "linux") && settings.style == HudStyle::Glass;
        let hud = if lines.is_empty() {
            None
        } else {
            render_hud(&lines, shared.scale, settings.style, hud_blur)
                .map(|image| (image, lines.join("|")))
        };
        (toast, hud)
    };
    let now = Instant::now();
    let attempts = if force {
        if cfg!(windows) { 4 } else { 40 }
    } else {
        1
    };
    let send_panel = |slot: usize,
                      anchor: Anchor,
                      key: String,
                      image: &RgbaImage,
                      ttl: u32,
                      entry: &mut SentPanel|
     -> Result<(), String> {
        let force_now = force && slot == 0;
        if !force_now && entry.key.as_deref() == Some(key.as_str()) {
            if slot == 0
                || entry
                    .at
                    .map(|at| now.duration_since(at) < HUD_KEEPALIVE)
                    .unwrap_or(false)
            {
                return Ok(());
            }
        }
        let style = if slot == 0 {
            settings.toast_style
        } else {
            settings.style
        };
        let blur = cfg!(target_os = "linux") && style == HudStyle::Glass;
        let radius = if blur {
            if slot == 0 {
                TOAST_RADIUS * shared.scale
            } else {
                HUD_RADIUS * shared.scale
            }
        } else {
            0.0
        };
        send_image(
            &shared.socket,
            image,
            shared.scale,
            ttl,
            slot,
            anchor.index(),
            blur,
            radius,
            attempts,
        )?;
        entry.key = Some(key);
        entry.at = Some(now);
        Ok(())
    };
    if let Some((image, seq, ttl)) = toast_payload {
        send_panel(
            0,
            settings.toast_anchor,
            seq.to_string(),
            &image,
            ttl,
            &mut sent.toast,
        )?;
    }
    if let Some((image, key)) = hud_payload {
        send_panel(
            1,
            settings.hud_anchor,
            key,
            &image,
            HUD_TTL_MS,
            &mut sent.hud,
        )?;
    }
    Ok(())
}

fn hud_lines(
    show_fps: bool,
    fps: Option<u32>,
    show_resources: bool,
    usage: Option<ResourceUsage>,
    layout: HudLayout,
) -> Vec<String> {
    let fps = show_fps.then(|| {
        format!(
            "FPS {}",
            fps.map(|value| value.to_string())
                .unwrap_or_else(|| "--".into())
        )
    });
    let (cpu, ram) = if show_resources {
        match usage {
            Some(usage) => (
                format!("CPU {:.0}%", usage.cpu_percent),
                format!("RAM {}", format_bytes(usage.memory_bytes)),
            ),
            None => ("CPU --".into(), "RAM --".into()),
        }
    } else {
        (String::new(), String::new())
    };
    match layout {
        HudLayout::Default => {
            let mut lines = Vec::new();
            if let Some(fps) = fps {
                lines.push(fps);
            }
            if show_resources {
                lines.push(format!("{cpu}   {ram}"));
            }
            lines
        }
        HudLayout::Row => {
            let mut parts = Vec::new();
            if let Some(fps) = fps {
                parts.push(fps);
            }
            if show_resources {
                parts.extend([cpu, ram]);
            }
            if parts.is_empty() {
                Vec::new()
            } else {
                vec![parts.join("   ")]
            }
        }
        HudLayout::Column => {
            let mut lines = Vec::new();
            if let Some(fps) = fps {
                lines.push(fps);
            }
            if show_resources {
                lines.extend([cpu, ram]);
            }
            lines
        }
    }
}

fn format_bytes(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = MB * 1024.0;
    let bytes = bytes as f64;
    if bytes >= GB {
        format!("{:.1} GB", bytes / GB)
    } else {
        format!("{:.0} MB", bytes / MB)
    }
}

fn read_fps(base: &Path) -> Option<u32> {
    let now = SystemTime::now();
    let mut best: Option<u32> = None;
    for suffix in ["gl", "vk", "dx"] {
        let mut name = base.as_os_str().to_os_string();
        name.push(".");
        name.push(suffix);
        let path = PathBuf::from(name);
        let Ok(metadata) = std::fs::metadata(&path) else {
            continue;
        };
        let fresh = metadata
            .modified()
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .map(|age| age < Duration::from_secs(3))
            .unwrap_or(false);
        if !fresh {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if let Some(fps) = text
            .lines()
            .find_map(|line| line.trim().strip_prefix("fps="))
            .and_then(|value| value.trim().parse::<u32>().ok())
        {
            best = Some(best.map_or(fps, |current| current.max(fps)));
        }
    }
    best
}

thread_local! {
    static HUD_FONTS: RefCell<Option<(FontVec, FontVec)>> = const { RefCell::new(None) };
}

fn render_hud(lines: &[String], scale: f32, style: HudStyle, blur: bool) -> Option<RgbaImage> {
    HUD_FONTS.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            let regular = load_font(false).ok()?;
            let bold = load_font(true).ok()?;
            *slot = Some((regular, bold));
        }
        let (regular, _bold) = slot.as_ref()?;
        let px = 13.0 * scale;
        let line_height = 22.0 * scale;
        let (pad_x, pad_y, min_width) = match style {
            HudStyle::Minimal => (6.0 * scale, 4.0 * scale, 0.0),
            _ => (14.0 * scale, 9.0 * scale, 120.0 * scale),
        };
        let widest = lines
            .iter()
            .map(|line| text_width(regular, line, px))
            .fold(0.0_f32, f32::max);
        let width = (widest + pad_x * 2.0).max(min_width).ceil() as u32;
        let height = (pad_y * 2.0 + line_height * lines.len() as f32).ceil() as u32;
        let mut canvas = RgbaImage::from_pixel(width, height, Rgba([0, 0, 0, 0]));
        let radius = HUD_RADIUS * scale;
        match style {
            HudStyle::Glass => {
                if !blur {
                    draw_round_rect(
                        &mut canvas,
                        0.0,
                        0.0,
                        width as f32,
                        height as f32,
                        radius,
                        [0, 0, 0, 104],
                    );
                }
            }
            HudStyle::Solid => draw_round_rect(
                &mut canvas,
                0.0,
                0.0,
                width as f32,
                height as f32,
                radius,
                [12, 12, 16, 252],
            ),
            HudStyle::Outline => {
                draw_round_rect(
                    &mut canvas,
                    0.0,
                    0.0,
                    width as f32,
                    height as f32,
                    radius,
                    [255, 255, 255, 80],
                );
                let border = (1.0 * scale).max(1.0);
                draw_round_rect(
                    &mut canvas,
                    border,
                    border,
                    width as f32 - border * 2.0,
                    height as f32 - border * 2.0,
                    (radius - border).max(0.0),
                    [16, 16, 22, 225],
                );
            }
            HudStyle::Minimal => {}
        }
        let text_color = match style {
            HudStyle::Minimal => [255, 255, 255, 255],
            _ => [244, 244, 250, 255],
        };
        for (index, line) in lines.iter().enumerate() {
            let baseline = pad_y + line_height * index as f32 + 15.5 * scale;
            if style == HudStyle::Minimal {
                let shadow = [0, 0, 0, 210];
                let offset = scale.max(1.0);
                for (dx, dy) in [
                    (-offset, 0.0),
                    (offset, 0.0),
                    (0.0, -offset),
                    (0.0, offset),
                    (0.0, offset * 1.5),
                ] {
                    draw_text(
                        &mut canvas,
                        regular,
                        line,
                        pad_x + dx,
                        baseline + dy,
                        px,
                        shadow,
                        width as f32 - pad_x * 2.0,
                    );
                }
            }
            draw_text(
                &mut canvas,
                regular,
                line,
                pad_x,
                baseline,
                px,
                text_color,
                width as f32 - pad_x * 2.0,
            );
        }
        Some(canvas)
    })
}

fn text_width(font: &FontVec, text: &str, px: f32) -> f32 {
    let scaled = font.as_scaled(PxScale::from(px));
    text.chars()
        .map(|ch| scaled.h_advance(font.glyph_id(ch)))
        .sum()
}

pub fn send_toast(
    socket: &Path,
    title: &str,
    message: &str,
    image: Option<&Path>,
    anchor: &str,
    style: &str,
    scale: f32,
    duration_ms: u32,
) -> Result<(), String> {
    let scale = scale.clamp(1.0, 3.0);
    let style = HudStyle::from_toast_name(style);
    let blur = cfg!(target_os = "linux") && style == HudStyle::Glass;
    let rgba = toast_image(title, message, image, scale, style, blur)?;
    let duration_ms = duration_ms.clamp(
        config::OVERLAY_TOAST_MIN_MS,
        config::OVERLAY_TOAST_MAX_MS,
    );
    send_image(
        socket,
        &rgba,
        scale,
        duration_ms,
        0,
        Anchor::from_name(anchor).index(),
        blur,
        TOAST_RADIUS * scale,
        if cfg!(windows) { 4 } else { 40 },
    )
}

fn send_image(
    socket: &Path,
    rgba: &RgbaImage,
    scale: f32,
    ttl: u32,
    slot: usize,
    anchor: u8,
    blur: bool,
    radius: f32,
    attempts: usize,
) -> Result<(), String> {
    let (width, height) = rgba.dimensions();
    let data = rgba.as_raw().as_slice();
    let mut header = [0_u8; 44];
    header[0..4].copy_from_slice(&MAGIC.to_le_bytes());
    header[4..8].copy_from_slice(&VERSION.to_le_bytes());
    header[8..12].copy_from_slice(&width.to_le_bytes());
    header[12..16].copy_from_slice(&height.to_le_bytes());
    header[16..20].copy_from_slice(&ttl.to_le_bytes());
    header[20..24].copy_from_slice(&(data.len() as u32).to_le_bytes());
    header[24..28].copy_from_slice(&scale.to_le_bytes());
    header[28..32].copy_from_slice(&(slot as u32).to_le_bytes());
    header[32..36].copy_from_slice(&(anchor as u32).to_le_bytes());
    header[36..40].copy_from_slice(&(u32::from(blur)).to_le_bytes());
    header[40..44].copy_from_slice(&radius.to_le_bytes());

    #[cfg(windows)]
    {
        use std::io::{Read, Write};
        use std::net::{SocketAddr, TcpStream};

        let address: SocketAddr = socket
            .to_string_lossy()
            .parse()
            .map_err(|error| format!("Dirección del overlay no válida: {error}"))?;
        let mut stream = None;
        for _ in 0..attempts.clamp(1, 4) {
            match TcpStream::connect_timeout(&address, Duration::from_millis(250)) {
                Ok(value) => {
                    stream = Some(value);
                    break;
                }
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
        let mut stream = stream.ok_or("El overlay del juego no está disponible")?;
        stream
            .set_write_timeout(Some(Duration::from_millis(800)))
            .ok();
        stream
            .set_read_timeout(Some(Duration::from_millis(800)))
            .ok();
        stream
            .write_all(&header)
            .and_then(|_| stream.write_all(data))
            .map_err(|error| error.to_string())?;
        let mut ack = [0_u8; 1];
        stream
            .read_exact(&mut ack)
            .map_err(|error| error.to_string())?;
        if ack[0] != 1 {
            return Err("El overlay del juego no pudo dibujar la notificación".into());
        }
        Ok(())
    }

    #[cfg(not(any(unix, windows)))]
    {
        let _ = (socket, data, attempts);
        return Err("El socket del overlay no está disponible en este sistema".into());
    }

    #[cfg(unix)]
    {
        use std::io::{Read, Write};
        use std::os::unix::net::UnixStream;

        let mut stream = None;
        for _ in 0..attempts.max(1) {
            match UnixStream::connect(socket) {
                Ok(value) => {
                    stream = Some(value);
                    break;
                }
                Err(_) => {
                    if attempts <= 1 {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
        let mut stream = stream.ok_or("El overlay del juego no está disponible")?;
        stream
            .set_write_timeout(Some(Duration::from_millis(500)))
            .ok();
        stream
            .set_read_timeout(Some(Duration::from_millis(500)))
            .ok();
        stream
            .write_all(&header)
            .and_then(|_| stream.write_all(data))
            .map_err(|error| error.to_string())?;
        let mut ack = [0_u8; 1];
        stream
            .read_exact(&mut ack)
            .map_err(|error| error.to_string())?;
        if ack[0] != 1 {
            return Err("El overlay del juego rechazó la notificación".into());
        }
        Ok(())
    }
}

fn toast_image(
    title: &str,
    message: &str,
    image: Option<&Path>,
    scale: f32,
    style: HudStyle,
    blur: bool,
) -> Result<RgbaImage, String> {
    let scale = scale.clamp(1.0, 3.0);
    let width = (WIDTH * scale).round() as u32;
    let height = (HEIGHT * scale).round() as u32;
    let mut canvas = RgbaImage::from_pixel(width, height, Rgba([0, 0, 0, 0]));
    if !blur {
        draw_toast_background(&mut canvas, scale, style);
    }

    let regular = load_font(false)?;
    let bold = load_font(true)?;
    let padding = 12.0 * scale;
    let thumb_size = 34.0 * scale;
    let icon_size = 32.0 * scale;
    let gap = 10.0 * scale;
    let mut text_x = padding + 3.0 * scale + gap;
    let title = if title.trim().is_empty() {
        "Captura guardada"
    } else {
        title.trim()
    };
    let game_mode = title.eq_ignore_ascii_case("GameMode");
    let mut drew_thumb = false;
    if let Some(path) = image {
        if let Ok(source) = image::open(path) {
            drew_thumb = true;
            let thumb = source
                .resize_to_fill(thumb_size as u32, thumb_size as u32, FilterType::Triangle)
                .to_rgba8();
            let x = padding;
            let y = (height as f32 - thumb_size) * 0.5;
            let tx = x as i32;
            let ty = y as i32;
            for (px, py, pixel) in thumb.enumerate_pixels() {
                let coverage = round_coverage(
                    px as f32 + 0.5,
                    py as f32 + 0.5,
                    thumb_size,
                    thumb_size,
                    8.0 * scale,
                );
                blend_pixel(
                    &mut canvas,
                    tx + px as i32,
                    ty + py as i32,
                    [pixel[0], pixel[1], pixel[2], pixel[3]],
                    coverage,
                );
            }
            text_x = padding + thumb_size + gap;
        }
    }
    if !drew_thumb {
        if game_mode {
            draw_game_mode_icon(
                &mut canvas,
                padding,
                (height as f32 - icon_size) * 0.5,
                icon_size,
                scale,
            );
            text_x = padding + icon_size + gap;
        } else if let Some(color) = gamepad_notice_color(title) {
            draw_gamepad_icon(
                &mut canvas,
                padding,
                (height as f32 - icon_size) * 0.5,
                icon_size,
                color,
            );
            text_x = padding + icon_size + gap;
        } else {
            draw_round_rect(
                &mut canvas,
                padding,
                (height as f32 - 32.0 * scale) * 0.5,
                3.0 * scale,
                32.0 * scale,
                1.5 * scale,
                [230, 80, 60, 255],
            );
        }
    }

    let max_width = (width as f32 - text_x - padding).max(1.0);
    draw_text(
        &mut canvas,
        &bold,
        title,
        text_x,
        25.0 * scale,
        13.0 * scale,
        [246, 246, 250, 255],
        max_width,
    );
    draw_text(
        &mut canvas,
        &regular,
        message.trim(),
        text_x,
        43.0 * scale,
        11.0 * scale,
        [168, 168, 178, 255],
        max_width,
    );
    Ok(canvas)
}

fn draw_toast_background(canvas: &mut RgbaImage, scale: f32, style: HudStyle) {
    let width = canvas.width() as f32;
    let height = canvas.height() as f32;
    let radius = TOAST_RADIUS * scale;
    match style {
        HudStyle::Solid => {
            draw_round_rect(canvas, 0.0, 0.0, width, height, radius, [12, 12, 16, 252]);
        }
        HudStyle::Outline => {
            draw_round_rect(
                canvas,
                0.0,
                0.0,
                width,
                height,
                radius,
                [255, 255, 255, 80],
            );
            let border = (1.0 * scale).max(1.0);
            draw_round_rect(
                canvas,
                border,
                border,
                width - border * 2.0,
                height - border * 2.0,
                (radius - border).max(0.0),
                [16, 16, 22, 225],
            );
        }
        HudStyle::Glass | HudStyle::Minimal => {
            draw_round_rect(canvas, 0.0, 0.0, width, height, radius, [0, 0, 0, 104]);
        }
    }
}

fn gamepad_notice_color(title: &str) -> Option<[u8; 4]> {
    let lower = title.to_lowercase();
    if lower.contains("crítica") || lower.contains("critical") {
        Some([230, 80, 60, 255])
    } else if lower.contains("bater") || lower.contains("battery") {
        Some([226, 150, 60, 255])
    } else if lower.contains("mando") || lower.contains("controller") {
        Some([64, 120, 230, 255])
    } else {
        None
    }
}

fn draw_gamepad_icon(
    canvas: &mut RgbaImage,
    x: f32,
    y: f32,
    size: f32,
    color: [u8; 4],
) {
    draw_round_rect(canvas, x, y, size, size, size * 0.28, color);
    draw_round_rect(
        canvas,
        x + size * 0.12,
        y + size * 0.34,
        size * 0.76,
        size * 0.32,
        size * 0.16,
        [250, 250, 255, 255],
    );
    draw_round_rect(
        canvas,
        x + size * 0.24,
        y + size * 0.47,
        size * 0.18,
        size * 0.05,
        size * 0.02,
        color,
    );
    draw_round_rect(
        canvas,
        x + size * 0.30,
        y + size * 0.405,
        size * 0.06,
        size * 0.18,
        size * 0.02,
        color,
    );
    draw_round_rect(
        canvas,
        x + size * 0.58,
        y + size * 0.40,
        size * 0.09,
        size * 0.09,
        size * 0.045,
        color,
    );
    draw_round_rect(
        canvas,
        x + size * 0.67,
        y + size * 0.49,
        size * 0.09,
        size * 0.09,
        size * 0.045,
        color,
    );
}

fn draw_game_mode_icon(canvas: &mut RgbaImage, x: f32, y: f32, size: f32, _scale: f32) {
    draw_round_rect(
        canvas,
        x,
        y,
        size,
        size,
        size * 0.28,
        [230, 80, 60, 255],
    );
    let normalized = [
        (0.58, 0.10),
        (0.25, 0.56),
        (0.47, 0.56),
        (0.40, 0.90),
        (0.76, 0.42),
        (0.53, 0.42),
        (0.64, 0.10),
    ];
    let points: Vec<(f32, f32)> = normalized
        .iter()
        .map(|(px, py)| (x + px * size, y + py * size))
        .collect();
    draw_polygon(canvas, &points, [255, 255, 255, 255]);
}

fn draw_polygon(canvas: &mut RgbaImage, points: &[(f32, f32)], color: [u8; 4]) {
    if points.len() < 3 {
        return;
    }
    let min_x = points
        .iter()
        .map(|point| point.0)
        .fold(f32::INFINITY, f32::min)
        .floor() as i32;
    let max_x = points
        .iter()
        .map(|point| point.0)
        .fold(f32::NEG_INFINITY, f32::max)
        .ceil() as i32;
    let min_y = points
        .iter()
        .map(|point| point.1)
        .fold(f32::INFINITY, f32::min)
        .floor() as i32;
    let max_y = points
        .iter()
        .map(|point| point.1)
        .fold(f32::NEG_INFINITY, f32::max)
        .ceil() as i32;
    const SAMPLES: u32 = 3;
    for py in min_y..max_y {
        for px in min_x..max_x {
            let mut hits = 0_u32;
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let sample_x = px as f32 + (sx as f32 + 0.5) / SAMPLES as f32;
                    let sample_y = py as f32 + (sy as f32 + 0.5) / SAMPLES as f32;
                    if point_in_polygon(sample_x, sample_y, points) {
                        hits += 1;
                    }
                }
            }
            if hits > 0 {
                blend_pixel(
                    canvas,
                    px,
                    py,
                    color,
                    hits as f32 / (SAMPLES * SAMPLES) as f32,
                );
            }
        }
    }
}

fn point_in_polygon(x: f32, y: f32, points: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let mut index = points.len() - 1;
    for current in 0..points.len() {
        let (x1, y1) = points[current];
        let (x2, y2) = points[index];
        if (y1 > y) != (y2 > y)
            && x < (x2 - x1) * (y - y1) / (y2 - y1) + x1
        {
            inside = !inside;
        }
        index = current;
    }
    inside
}

fn load_font(bold: bool) -> Result<FontVec, String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "linux")]
    {
        const REGULAR: &[&str] = &[
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/liberation-sans/LiberationSans-Regular.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        ];
        const BOLD: &[&str] = &[
            "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/liberation-sans/LiberationSans-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        ];
        for path in if bold { BOLD } else { REGULAR } {
            candidates.push(PathBuf::from(path));
        }
    }
    #[cfg(target_os = "windows")]
    {
        let windir = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("C:\\Windows"));
        let fonts = windir.join("Fonts");
        let names = if bold {
            ["segoeuib.ttf", "arialbd.ttf", "tahomabd.ttf"]
        } else {
            ["segoeui.ttf", "arial.ttf", "tahoma.ttf"]
        };
        for name in names {
            candidates.push(fonts.join(name));
        }
    }
    for path in candidates {
        if let Ok(bytes) = std::fs::read(&path) {
            if let Ok(font) = FontVec::try_from_vec(bytes) {
                return Ok(font);
            }
        }
    }
    Err("No se encontró una fuente del sistema para la notificación".into())
}

fn draw_text(
    canvas: &mut RgbaImage,
    font: &FontVec,
    text: &str,
    x: f32,
    baseline: f32,
    px: f32,
    color: [u8; 4],
    max_width: f32,
) {
    let scaled = font.as_scaled(PxScale::from(px));
    let mut fitted = String::new();
    let mut width = 0.0;
    for ch in text.chars() {
        let advance = scaled.h_advance(font.glyph_id(ch));
        if width + advance > max_width {
            fitted.push('…');
            break;
        }
        fitted.push(ch);
        width += advance;
    }
    let mut caret = x;
    for ch in fitted.chars() {
        let glyph = font.glyph_id(ch).with_scale(px);
        if let Some(outline) = font.outline_glyph(glyph) {
            let bounds = outline.px_bounds();
            outline.draw(|gx, gy, coverage| {
                blend_pixel(
                    canvas,
                    caret as i32 + bounds.min.x as i32 + gx as i32,
                    baseline as i32 + bounds.min.y as i32 + gy as i32,
                    color,
                    coverage,
                );
            });
        }
        caret += scaled.h_advance(font.glyph_id(ch));
    }
}

fn draw_round_rect(
    canvas: &mut RgbaImage,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    radius: f32,
    color: [u8; 4],
) {
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let x1 = (x + width).ceil() as i32;
    let y1 = (y + height).ceil() as i32;
    for py in y0..y1 {
        for px in x0..x1 {
            let coverage = round_coverage(
                px as f32 + 0.5 - x,
                py as f32 + 0.5 - y,
                width,
                height,
                radius,
            );
            if coverage > 0.0 {
                blend_pixel(canvas, px, py, color, coverage);
            }
        }
    }
}

fn round_coverage(x: f32, y: f32, width: f32, height: f32, radius: f32) -> f32 {
    let radius = radius.min(width * 0.5).min(height * 0.5).max(0.0);
    let cx = x.clamp(radius, width - radius);
    let cy = y.clamp(radius, height - radius);
    let dx = x - cx;
    let dy = y - cy;
    let distance = (dx * dx + dy * dy).sqrt();
    (radius - distance + 0.5).clamp(0.0, 1.0)
}

fn blend_pixel(canvas: &mut RgbaImage, x: i32, y: i32, color: [u8; 4], coverage: f32) {
    if x < 0 || y < 0 || x >= canvas.width() as i32 || y >= canvas.height() as i32 {
        return;
    }
    let source_alpha = (color[3] as f32 / 255.0) * coverage.clamp(0.0, 1.0);
    if source_alpha <= 0.0 {
        return;
    }
    let target = canvas.get_pixel_mut(x as u32, y as u32);
    let target_alpha = target[3] as f32 / 255.0;
    let out_alpha = source_alpha + target_alpha * (1.0 - source_alpha);
    if out_alpha <= 0.0 {
        return;
    }
    for channel in 0..3 {
        target[channel] = ((color[channel] as f32 * source_alpha
            + target[channel] as f32 * target_alpha * (1.0 - source_alpha))
            / out_alpha)
            .round()
            .clamp(0.0, 255.0) as u8;
    }
    target[3] = (out_alpha * 255.0).round().clamp(0.0, 255.0) as u8;
}

fn safe_id(value: &str) -> String {
    let id: String = value
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    if id.is_empty() {
        "game".into()
    } else {
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_tiene_tamano_fisico_y_pixeles() {
        let image = toast_image(
            "Captura guardada",
            "Hollow Knight",
            None,
            2.0,
            HudStyle::Glass,
            false,
        )
        .unwrap();
        assert_eq!(image.dimensions(), (720, 120));
        assert!(image.pixels().any(|pixel| pixel[3] > 0));
    }

    #[test]
    fn toast_cambia_de_estilo_sin_volverse_transparente() {
        let glass = toast_image(
            "Captura guardada",
            "Hollow Knight",
            None,
            1.0,
            HudStyle::Glass,
            false,
        )
        .unwrap();
        let minimal = toast_image(
            "Captura guardada",
            "Hollow Knight",
            None,
            1.0,
            HudStyle::Minimal,
            false,
        )
        .unwrap();
        let solid = toast_image(
            "Captura guardada",
            "Hollow Knight",
            None,
            1.0,
            HudStyle::Solid,
            false,
        )
        .unwrap();
        let outline = toast_image(
            "Captura guardada",
            "Hollow Knight",
            None,
            1.0,
            HudStyle::Outline,
            false,
        )
        .unwrap();
        assert_eq!(glass, minimal);
        assert_ne!(glass.get_pixel(340, 30), solid.get_pixel(340, 30));
        assert_eq!(glass.get_pixel(180, 0), glass.get_pixel(340, 30));
        assert_eq!(solid.get_pixel(180, 0), solid.get_pixel(340, 30));
        assert!(outline.get_pixel(180, 0)[0] > 120);
        assert!(solid.get_pixel(180, 0)[3] > 240);
    }

    #[test]
    fn toast_glass_con_blur_deja_el_fondo_al_shader() {
        let image = toast_image(
            "Captura guardada",
            "Hollow Knight",
            None,
            1.0,
            HudStyle::Glass,
            true,
        )
        .unwrap();
        assert_eq!(image.get_pixel(0, 0)[3], 0);
        assert_eq!(image.get_pixel(340, 30)[3], 0);
        assert!(image.pixels().any(|pixel| pixel[3] == 255));
    }

    #[test]
    fn aviso_de_mando_tiene_icono_propio() {
        let image = toast_image(
            "Mando conectado",
            "DualSense",
            None,
            1.0,
            HudStyle::Glass,
            false,
        )
        .unwrap();
        let icon = image.get_pixel(15, 30);
        assert_eq!(icon[3], 255);
        assert!(icon[2] > icon[0]);
        let battery = toast_image(
            "Batería baja",
            "DualSense · 20%",
            None,
            1.0,
            HudStyle::Glass,
            false,
        )
        .unwrap();
        let icon = battery.get_pixel(15, 30);
        assert_eq!(icon[3], 255);
        assert!(icon[0] > icon[2]);
    }

    #[test]
    fn gamemode_tiene_icono_propio() {
        let image = toast_image(
            "GameMode",
            "Juego lanzado con GameMode",
            None,
            1.0,
            HudStyle::Glass,
            false,
        )
        .unwrap();
        let icon = image.get_pixel(15, 30);
        assert_eq!(icon[3], 255);
        assert!(icon[0] > icon[1]);
    }

    #[test]
    fn socket_se_guarda_en_temporal() {
        let path = std::env::temp_dir().join(format!(
            "auera-overlay-{}-{}.sock",
            std::process::id(),
            safe_id("steam:123")
        ));
        assert!(path.to_string_lossy().contains("steam_123"));
    }

    #[test]
    fn hud_formatea_fps_recursos_y_bytes() {
        let usage = ResourceUsage {
            cpu_percent: 37.4,
            memory_bytes: 2 * 1024 * 1024 * 1024,
        };
        let lines = hud_lines(true, Some(144), true, Some(usage), HudLayout::Default);
        assert_eq!(lines[0], "FPS 144");
        assert_eq!(lines[1], "CPU 37%   RAM 2.0 GB");
        assert_eq!(
            hud_lines(true, None, false, None, HudLayout::Default),
            vec!["FPS --"]
        );
        assert_eq!(
            hud_lines(false, Some(144), true, Some(usage), HudLayout::Default),
            vec!["CPU 37%   RAM 2.0 GB"]
        );
        assert!(hud_lines(false, Some(144), false, Some(usage), HudLayout::Default).is_empty());
        assert!(hud_lines(false, None, false, None, HudLayout::Row).is_empty());
        assert_eq!(format_bytes(512 * 1024 * 1024), "512 MB");
    }

    #[test]
    fn hud_respeta_la_distribucion_elegida() {
        let usage = ResourceUsage {
            cpu_percent: 37.4,
            memory_bytes: 2 * 1024 * 1024 * 1024,
        };
        assert_eq!(
            hud_lines(true, Some(144), true, Some(usage), HudLayout::Row),
            vec!["FPS 144   CPU 37%   RAM 2.0 GB"]
        );
        assert_eq!(
            hud_lines(true, Some(144), true, Some(usage), HudLayout::Column),
            vec!["FPS 144", "CPU 37%", "RAM 2.0 GB"]
        );
        assert_eq!(HudLayout::from_name("row"), HudLayout::Row);
        assert_eq!(HudLayout::from_name("column"), HudLayout::Column);
        assert_eq!(HudLayout::from_name("otro"), HudLayout::Default);
    }

    #[test]
    fn hud_mantiene_vivo_el_panel_entre_envios() {
        let ttl = Duration::from_millis(HUD_TTL_MS as u64);
        let worst_keepalive = HUD_KEEPALIVE + HUD_REFRESH * 2;
        assert!(
            ttl > worst_keepalive,
            "el TTL del HUD debe superar el intervalo máximo entre reenvíos"
        );
    }

    #[test]
    fn hud_se_dibuja_con_transparencia() {
        let image =
            render_hud(&["FPS 60".into()], 1.0, HudStyle::Glass, false).expect("fuente del sistema");
        assert!(image.width() >= 120);
        assert!(image.height() >= 40);
        assert!(image.pixels().any(|pixel| pixel[3] > 0));
        assert!(image.pixels().any(|pixel| pixel[3] == 0));
    }

    #[test]
    fn hud_por_defecto_sin_borde_y_radio_18() {
        let image = render_hud(&["FPS 60".into()], 1.0, HudStyle::Glass, false).unwrap();
        let top = image.get_pixel(image.width() / 2, 0);
        assert_eq!(top[3], 104);
        assert_eq!(top[0], 0);
        assert_eq!(image.get_pixel(1, 8)[3], 0);
    }

    #[test]
    fn hud_glass_con_blur_deja_el_fondo_al_shader() {
        let image =
            render_hud(&["FPS 60".into()], 1.0, HudStyle::Glass, true).expect("fuente del sistema");
        assert_eq!(image.get_pixel(image.width() / 2, 0)[3], 0);
        assert!(image.pixels().any(|pixel| pixel[3] == 255));
    }

    #[test]
    fn estilos_alternativos_del_hud() {
        assert_eq!(HudStyle::from_name("solid"), HudStyle::Solid);
        assert_eq!(HudStyle::from_name("outline"), HudStyle::Outline);
        assert_eq!(HudStyle::from_name("minimal"), HudStyle::Minimal);
        assert_eq!(HudStyle::from_name("desconocido"), HudStyle::Glass);
        assert_eq!(HudStyle::from_toast_name("solid"), HudStyle::Solid);
        assert_eq!(HudStyle::from_toast_name("outline"), HudStyle::Outline);
        assert_eq!(HudStyle::from_toast_name("minimal"), HudStyle::Glass);

        let outline = render_hud(&["FPS 60".into()], 1.0, HudStyle::Outline, false).unwrap();
        let border = outline.get_pixel(outline.width() / 2, 0);
        assert!(border[0] > 200);
        assert!(border[3] > 40);

        let solid = render_hud(&["FPS 60".into()], 1.0, HudStyle::Solid, false).unwrap();
        assert_eq!(solid.get_pixel(solid.width() / 2, 0)[3], 252);

        let minimal = render_hud(&["FPS 60".into()], 1.0, HudStyle::Minimal, false).unwrap();
        assert_eq!(minimal.get_pixel(0, 0)[3], 0);
        assert!(minimal.pixels().any(|pixel| pixel[3] > 0));
    }

    #[test]
    fn interpreta_anclas_del_overlay() {
        assert_eq!(Anchor::from_name("top_left").index(), 0);
        assert_eq!(Anchor::from_name("center").index(), 4);
        assert_eq!(Anchor::from_name("bottom_right").index(), 8);
        assert_eq!(Anchor::from_name("desconocido").index(), 0);
    }

    #[test]
    fn lee_los_fps_mas_altos_de_las_capas() {
        let base = std::env::temp_dir().join(format!("auera-fps-{}", std::process::id()));
        std::fs::write(format!("{}.vk", base.display()), "fps=59\n").unwrap();
        std::fs::write(format!("{}.gl", base.display()), "fps=12\n").unwrap();
        assert_eq!(read_fps(&base), Some(59));
        let _ = std::fs::remove_file(format!("{}.vk", base.display()));
        let _ = std::fs::remove_file(format!("{}.gl", base.display()));
    }
}
