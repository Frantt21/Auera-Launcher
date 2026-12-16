use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

static TOAST: OnceLock<Mutex<Option<Toast>>> = OnceLock::new();
static TOAST_ID: AtomicU64 = AtomicU64::new(1);
static SOCKET_STARTED: OnceLock<()> = OnceLock::new();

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

pub(crate) fn start_socket_server() {
    let Some(path) = std::env::var_os("AUERA_OVERLAY_SOCKET").map(std::path::PathBuf::from) else {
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

fn read_toast(stream: &mut UnixStream) -> Option<Toast> {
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

pub(crate) fn log(message: &str) {
    use std::io::Write;
    let Some(path) = std::env::var_os("AUERA_OVERLAY_LOG") else {
        return;
    };
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{message}");
    }
}
