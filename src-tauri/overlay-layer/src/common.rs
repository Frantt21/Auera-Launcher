use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::net::UnixListener;
#[cfg(windows)]
use std::net::TcpListener;

static PANELS: OnceLock<Mutex<[Option<Toast>; 2]>> = OnceLock::new();
static TOAST_ID: AtomicU64 = AtomicU64::new(1);
static FRAMES: AtomicU64 = AtomicU64::new(0);
static STATS_STARTED: OnceLock<()> = OnceLock::new();
static LAST_RENDERED: AtomicU64 = AtomicU64::new(0);
static SOCKET_STARTED: OnceLock<()> = OnceLock::new();
static LOG_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();

const SOCKET_MAGIC: u32 = 0x5245_5541;
const SOCKET_VERSION: u32 = 3;
const HEADER_LEN: usize = 44;
const ANIMATE_IN_MS: f32 = 180.0;
const ANIMATE_OUT_MS: f32 = 220.0;
const SLIDE_DISTANCE: f32 = 12.0;

#[derive(Clone)]
pub(crate) struct Toast {
    pub(crate) id: u64,
    pub(crate) slot: usize,
    pub(crate) anchor: u8,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) data: Arc<Vec<u8>>,
    pub(crate) scale: f32,
    pub(crate) blur: bool,
    pub(crate) radius: f32,
    pub(crate) created: Instant,
    pub(crate) expires: Instant,
}

pub(crate) struct PositionedPanel {
    pub(crate) toast: Toast,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) opacity: f32,
}

fn ease_out_cubic(value: f32) -> f32 {
    let inverted = 1.0 - value;
    1.0 - inverted * inverted * inverted
}

fn toast_animation(toast: &Toast, now: Instant) -> (f32, f32, f32) {
    let elapsed_ms = now.saturating_duration_since(toast.created).as_secs_f32() * 1000.0;
    let remaining_ms = toast.expires.saturating_duration_since(now).as_secs_f32() * 1000.0;
    let enter = (elapsed_ms / ANIMATE_IN_MS).clamp(0.0, 1.0);
    let exit = (1.0 - remaining_ms / ANIMATE_OUT_MS).clamp(0.0, 1.0);
    let enter_eased = ease_out_cubic(enter);
    let exit_eased = exit * exit;
    let opacity = (enter_eased * (1.0 - exit_eased)).clamp(0.0, 1.0);
    let direction = if toast.anchor / 3 == 2 { 1.0 } else { -1.0 };
    let offset_y = direction
        * SLIDE_DISTANCE
        * toast.scale
        * ((1.0 - enter_eased) + exit_eased);
    (opacity, 0.0, offset_y)
}


/// Cuenta un fotograma presentado y mantiene actualizado el archivo de FPS
/// que lee Auera para el HUD. Cada API escribe en su propio archivo para que
/// las capas de Vulkan y OpenGL no se pisen entre sí.
pub(crate) fn record_frame(source: &'static str) {
    FRAMES.fetch_add(1, Ordering::Relaxed);
    STATS_STARTED.get_or_init(|| {
        let Some(base) = stats_target() else {
            return;
        };
        let path = stats_path(&base, source);
        std::thread::spawn(move || {
            let mut last = Instant::now();
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let now = Instant::now();
                let elapsed = now.duration_since(last).as_secs_f64();
                if elapsed < 0.25 {
                    continue;
                }
                let frames = FRAMES.swap(0, Ordering::Relaxed);
                let fps = (frames as f64 / elapsed).round() as u32;
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::write(&path, format!("fps={fps}\n"));
                last = now;
            }
        });
    });
}

fn stats_path(base: &Path, source: &str) -> PathBuf {
    let mut name = base.as_os_str().to_os_string();
    name.push(".");
    name.push(source);
    PathBuf::from(name)
}

fn stats_target() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("AUERA_OVERLAY_STATS") {
        return Some(PathBuf::from(path));
    }
    #[cfg(windows)]
    {
        return config_value("stats").map(PathBuf::from);
    }
    #[allow(unreachable_code)]
    None
}

fn panel_slots() -> &'static Mutex<[Option<Toast>; 2]> {
    PANELS.get_or_init(|| Mutex::new([None, None]))
}

/// Acuse de recibo del motor gráfico: la notificación ya se dibujó.
pub(crate) fn mark_rendered(id: u64) {
    LAST_RENDERED.fetch_max(id, Ordering::Release);
}

fn wait_rendered(id: u64, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if LAST_RENDERED.load(Ordering::Acquire) >= id {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(unix)]
pub(crate) fn start_socket_server() {
    let Some(path) = std::env::var_os("AUERA_OVERLAY_SOCKET").map(PathBuf::from) else {
        return;
    };
    SOCKET_STARTED.get_or_init(|| {
        std::thread::spawn(move || {
            let _ = std::fs::remove_file(&path);
            let listener = match UnixListener::bind(&path) {
                Ok(listener) => listener,
                Err(error) => {
                    log(&format!("socket: bind {}: {error}", path.display()));
                    return;
                }
            };
            log(&format!("socket: listening {}", path.display()));
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(
                    &path,
                    std::fs::Permissions::from_mode(0o600),
                );
            }
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    log("socket: accept error");
                    continue;
                };
                std::thread::spawn(move || {
                    let Some(toast) = read_toast(&mut stream) else {
                        return;
                    };
                    let id = toast.id;
                    let slot = toast.slot;
                    log(&format!(
                        "panel {slot}: {}x{} ancla {}",
                        toast.width, toast.height, toast.anchor
                    ));
                    if let Ok(mut slots) = panel_slots().lock() {
                        slots[slot] = Some(toast);
                    }
                    let rendered = slot != 0 || wait_rendered(id, Duration::from_millis(350));
                    if !rendered {
                        if let Ok(mut slots) = panel_slots().lock() {
                            if slots[slot].as_ref().map(|panel| panel.id) == Some(id) {
                                slots[slot] = None;
                            }
                        }
                    }
                    let _ = stream.write_all(&[u8::from(rendered)]);
                });
            }
            let _ = std::fs::remove_file(&path);
        });
    });
}

#[cfg(windows)]
fn config_value(key: &str) -> Option<String> {
    let path = std::env::var_os("AUERA_OVERLAY_CONFIG")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("APPDATA").map(|base| {
                PathBuf::from(base)
                    .join("auera")
                    .join("overlay")
                    .join("session.txt")
            })
        })?;
    let text = std::fs::read_to_string(path).ok()?;
    for line in text.lines() {
        let line = line.trim();
        if let Some((name, value)) = line.split_once('=') {
            if name.trim() == key {
                return Some(value.trim().to_string());
            }
        }
    }
    None
}

#[cfg(windows)]
pub(crate) fn configured_socket() -> Option<String> {
    std::env::var("AUERA_OVERLAY_SOCKET")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| config_value("socket"))
}

#[cfg(windows)]
pub(crate) fn start_socket_server() {
    let Some(address) = configured_socket() else {
        log("socket: sin dirección configurada");
        return;
    };
    SOCKET_STARTED.get_or_init(|| {
        std::thread::spawn(move || {
            let listener = match TcpListener::bind(&address) {
                Ok(listener) => listener,
                Err(error) => {
                    log(&format!("socket: bind {address}: {error}"));
                    return;
                }
            };
            log(&format!("socket: listening {address}"));
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    log("socket: accept error");
                    continue;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_millis(1000)));
                let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                if let Some(toast) = read_toast(&mut stream) {
                    let id = toast.id;
                    let slot = toast.slot;
                    log(&format!(
                        "panel {slot}: {}x{} ancla {}",
                        toast.width, toast.height, toast.anchor
                    ));
                    if let Ok(mut slots) = panel_slots().lock() {
                        slots[slot] = Some(toast);
                    }
                    // Solo se confirma si el motor gráfico llegó a dibujarlo.
                    // Si no, Auera muestra la ventana de notificaciones normal.
                    if wait_rendered(id, Duration::from_millis(350)) {
                        let _ = stream.write_all(&[1]);
                    } else {
                        if let Ok(mut slots) = panel_slots().lock() {
                            if slots[slot].as_ref().map(|toast| toast.id) == Some(id) {
                                slots[slot] = None;
                            }
                        }
                        let _ = stream.write_all(&[0]);
                    }
                }
            }
        });
    });
}

fn read_toast<R: Read>(stream: &mut R) -> Option<Toast> {
    let mut header = [0_u8; HEADER_LEN];
    stream.read_exact(&mut header).ok()?;
    let magic = u32::from_le_bytes(header[0..4].try_into().ok()?);
    let version = u32::from_le_bytes(header[4..8].try_into().ok()?);
    let width = u32::from_le_bytes(header[8..12].try_into().ok()?);
    let height = u32::from_le_bytes(header[12..16].try_into().ok()?);
    let ttl = u32::from_le_bytes(header[16..20].try_into().ok()?);
    let data_len = u32::from_le_bytes(header[20..24].try_into().ok()?);
    let scale = f32::from_le_bytes(header[24..28].try_into().ok()?).clamp(0.5, 4.0);
    let slot = u32::from_le_bytes(header[28..32].try_into().ok()?);
    let anchor = u32::from_le_bytes(header[32..36].try_into().ok()?);
    let blur = u32::from_le_bytes(header[36..40].try_into().ok()?) != 0;
    let radius = f32::from_le_bytes(header[40..44].try_into().ok()?).clamp(0.0, 128.0);
    if magic != SOCKET_MAGIC || version != SOCKET_VERSION || slot > 1 || anchor > 8 {
        return None;
    }
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return None;
    }
    let expected = width as usize * height as usize * 4;
    if data_len as usize != expected {
        return None;
    }
    let mut data = vec![0_u8; expected];
    stream.read_exact(&mut data).ok()?;
    let ttl = ttl.clamp(500, 10_000) as u64;
    let created = Instant::now();
    Some(Toast {
        id: TOAST_ID.fetch_add(1, Ordering::Relaxed),
        slot: slot as usize,
        anchor: anchor as u8,
        width,
        height,
        data: Arc::new(data),
        scale,
        blur,
        radius,
        created,
        expires: created + Duration::from_millis(ttl),
    })
}

pub(crate) fn current_panels() -> Vec<Toast> {
    let Ok(mut slots) = panel_slots().lock() else {
        return Vec::new();
    };
    let now = Instant::now();
    let mut panels = Vec::with_capacity(2);
    for panel in slots.iter_mut() {
        if panel.as_ref().map(|toast| toast.expires <= now).unwrap_or(false) {
            *panel = None;
        }
        if let Some(toast) = panel.as_ref() {
            panels.push(toast.clone());
        }
    }
    panels
}

pub(crate) fn layout_panels(
    panels: &[Toast],
    viewport_width: f32,
    viewport_height: f32,
) -> Vec<PositionedPanel> {
    let toast = panels.iter().find(|panel| panel.slot == 0);
    let mut positioned = Vec::with_capacity(panels.len());
    for order in [1_usize, 0_usize] {
        let Some(panel) = panels.iter().find(|panel| panel.slot == order) else {
            continue;
        };
        let scale = panel.scale;
        let margin = (16.0 * scale).max(panel.radius.ceil() + 1.0);
        let width = panel.width as f32;
        let height = panel.height as f32;
        let (x, mut y) = anchor_position(
            panel.anchor,
            width,
            height,
            viewport_width,
            viewport_height,
            margin,
        );
        if panel.slot == 1 {
            if let Some(toast) = toast {
                if toast.anchor == panel.anchor {
                    let shift = toast.height as f32 + 8.0 * scale;
                    if panel.anchor / 3 == 2 {
                        y -= shift;
                    } else {
                        y += shift;
                    }
                    y = y.clamp(0.0, (viewport_height - height).max(0.0));
                }
            }
        }
        let (opacity, offset_x, offset_y) = if panel.slot == 0 {
            toast_animation(panel, Instant::now())
        } else {
            (1.0, 0.0, 0.0)
        };
        positioned.push(PositionedPanel {
            toast: panel.clone(),
            x: x + offset_x,
            y: y + offset_y,
            opacity,
        });
    }
    positioned
}

fn anchor_position(
    anchor: u8,
    width: f32,
    height: f32,
    viewport_width: f32,
    viewport_height: f32,
    margin: f32,
) -> (f32, f32) {
    let x = match anchor % 3 {
        0 => margin,
        1 => (viewport_width - width) * 0.5,
        _ => viewport_width - width - margin,
    };
    let y = match anchor / 3 {
        0 => margin,
        1 => (viewport_height - height) * 0.5,
        _ => viewport_height - height - margin,
    };
    (
        x.clamp(0.0, (viewport_width - width).max(0.0)),
        y.clamp(0.0, (viewport_height - height).max(0.0)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(slot: usize, anchor: u8, width: u32, height: u32) -> Toast {
        let now = Instant::now();
        Toast {
            id: 1,
            slot,
            anchor,
            width,
            height,
            data: Arc::new(Vec::new()),
            scale: 1.0,
            blur: false,
            radius: 0.0,
            created: now - Duration::from_secs(1),
            expires: now + Duration::from_secs(10),
        }
    }

    #[test]
    fn coloca_paneles_en_anclas() {
        let (x, y) = anchor_position(0, 100.0, 50.0, 1000.0, 800.0, 16.0);
        assert_eq!((x, y), (16.0, 16.0));
        let (x, y) = anchor_position(8, 100.0, 50.0, 1000.0, 800.0, 16.0);
        assert_eq!((x, y), (884.0, 734.0));
        let (x, y) = anchor_position(4, 100.0, 50.0, 1000.0, 800.0, 16.0);
        assert_eq!((x, y), (450.0, 375.0));
    }

    #[test]
    fn apila_el_hud_si_comparte_ancla_con_la_notificacion() {
        let panels = layout_panels(&[panel(0, 0, 200, 60), panel(1, 0, 100, 40)], 1000.0, 800.0);
        assert_eq!(panels.len(), 2);
        assert_eq!(panels[0].toast.slot, 1);
        assert_eq!(panels[0].y, 84.0);
        assert_eq!(panels[1].toast.slot, 0);
        assert_eq!(panels[1].y, 16.0);
        assert_eq!(panels[1].opacity, 1.0);
    }

    #[test]
    fn anima_entrada_y_salida() {
        let now = Instant::now();
        let mut toast = panel(0, 0, 200, 60);
        toast.created = now;
        toast.expires = now + Duration::from_millis(1000);
        let (opacity, _, offset_y) = toast_animation(&toast, now);
        assert!(opacity < 0.05);
        assert!(offset_y < 0.0);

        let (opacity, _, offset_y) =
            toast_animation(&toast, now + Duration::from_millis(250));
        assert!((opacity - 1.0).abs() < 0.001);
        assert!(offset_y.abs() < 0.001);

        let (opacity, _, offset_y) =
            toast_animation(&toast, now + Duration::from_millis(950));
        assert!(opacity < 0.5);
        assert!(offset_y < 0.0);

        let (opacity, _, _) = toast_animation(&toast, now + Duration::from_millis(1000));
        assert!(opacity < 0.01);
    }
}

fn log_target() -> Option<PathBuf> {
    LOG_PATH
        .get_or_init(|| {
            if let Some(path) = std::env::var_os("AUERA_OVERLAY_LOG") {
                return Some(PathBuf::from(path));
            }
            #[cfg(windows)]
            {
                return config_value("log").map(PathBuf::from);
            }
            #[allow(unreachable_code)]
            None
        })
        .clone()
}

pub(crate) fn log(message: &str) {
    let Some(path) = log_target() else {
        return;
    };
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{message}");
    }
}
