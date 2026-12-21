use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::net::UnixListener;
#[cfg(windows)]
use std::net::TcpListener;

static TOAST: OnceLock<Mutex<Option<Toast>>> = OnceLock::new();
static TOAST_ID: AtomicU64 = AtomicU64::new(1);
#[cfg(windows)]
static LAST_RENDERED: AtomicU64 = AtomicU64::new(0);
static SOCKET_STARTED: OnceLock<()> = OnceLock::new();
static LOG_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();

const SOCKET_MAGIC: u32 = 0x5245_5541;
const SOCKET_VERSION: u32 = 1;

#[derive(Clone)]
pub(crate) struct Toast {
    pub(crate) id: u64,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) data: Arc<Vec<u8>>,
    pub(crate) scale: f32,
    pub(crate) expires: Instant,
}

fn toast_slot() -> &'static Mutex<Option<Toast>> {
    TOAST.get_or_init(|| Mutex::new(None))
}

/// Acuse de recibo del motor gráfico: la notificación ya se dibujó.
#[cfg(windows)]
pub(crate) fn mark_rendered(id: u64) {
    LAST_RENDERED.store(id, Ordering::Release);
}

#[cfg(windows)]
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
                if let Some(toast) = read_toast(&mut stream) {
                    log(&format!("toast: {}x{}", toast.width, toast.height));
                    if let Ok(mut slot) = toast_slot().lock() {
                        *slot = Some(toast);
                    }
                    let _ = stream.write_all(&[1]);
                }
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
                    log(&format!("toast: {}x{}", toast.width, toast.height));
                    if let Ok(mut slot) = toast_slot().lock() {
                        *slot = Some(toast);
                    }
                    // Solo se confirma si el motor gráfico llegó a dibujarla.
                    // Si no, Auera muestra la ventana de notificaciones normal.
                    if wait_rendered(id, Duration::from_millis(350)) {
                        let _ = stream.write_all(&[1]);
                    } else {
                        if let Ok(mut slot) = toast_slot().lock() {
                            if slot.as_ref().map(|toast| toast.id) == Some(id) {
                                *slot = None;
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
    let mut header = [0_u8; 28];
    stream.read_exact(&mut header).ok()?;
    let magic = u32::from_le_bytes(header[0..4].try_into().ok()?);
    let version = u32::from_le_bytes(header[4..8].try_into().ok()?);
    let width = u32::from_le_bytes(header[8..12].try_into().ok()?);
    let height = u32::from_le_bytes(header[12..16].try_into().ok()?);
    let ttl = u32::from_le_bytes(header[16..20].try_into().ok()?);
    let data_len = u32::from_le_bytes(header[20..24].try_into().ok()?);
    let scale = f32::from_le_bytes(header[24..28].try_into().ok()?).clamp(0.5, 4.0);
    if magic != SOCKET_MAGIC || version != SOCKET_VERSION {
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
    Some(Toast {
        id: TOAST_ID.fetch_add(1, Ordering::Relaxed),
        width,
        height,
        data: Arc::new(data),
        scale,
        expires: Instant::now() + Duration::from_millis(ttl),
    })
}

pub(crate) fn current_toast() -> Option<Toast> {
    let mut slot = toast_slot().lock().ok()?;
    let toast = slot.as_ref()?;
    if toast.expires <= Instant::now() {
        *slot = None;
        return None;
    }
    Some(toast.clone())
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
