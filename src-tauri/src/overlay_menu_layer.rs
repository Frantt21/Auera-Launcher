use std::sync::atomic::{AtomicBool, Ordering};

static ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

#[cfg(target_os = "linux")]
pub fn prepare(window: &tauri::WebviewWindow) -> bool {
    linux::prepare(window)
}

#[cfg(not(target_os = "linux"))]
pub fn prepare(_window: &tauri::WebviewWindow) -> bool {
    false
}

#[cfg(target_os = "linux")]
pub fn active_output() -> Option<String> {
    linux::active_output()
}

#[cfg(not(target_os = "linux"))]
pub fn active_output() -> Option<String> {
    None
}

#[cfg(target_os = "linux")]
pub fn select_output(window: &tauri::WebviewWindow, output: Option<&str>) -> bool {
    linux::select_output(window, output)
}

#[cfg(not(target_os = "linux"))]
pub fn select_output(_window: &tauri::WebviewWindow, _output: Option<&str>) -> bool {
    false
}

#[cfg(target_os = "linux")]
mod linux {
    use std::ffi::{c_char, c_int, c_void};
    use std::process::Command;

    use gtk::prelude::*;

    #[link(name = "gtk_layer_shell")]
    extern "C" {
        fn gtk_layer_is_supported() -> c_int;
        fn gtk_layer_init_for_window(window: *mut c_void);
        fn gtk_layer_set_namespace(window: *mut c_void, namespace: *const c_char);
        fn gtk_layer_set_layer(window: *mut c_void, layer: c_int);
        fn gtk_layer_set_keyboard_mode(window: *mut c_void, mode: c_int);
        fn gtk_layer_set_exclusive_zone(window: *mut c_void, zone: c_int);
        fn gtk_layer_set_anchor(window: *mut c_void, edge: c_int, anchored: c_int);
        fn gtk_layer_set_monitor(window: *mut c_void, monitor: *mut c_void);
    }

    const LAYER_OVERLAY: c_int = 3;
    const KEYBOARD_EXCLUSIVE: c_int = 1;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct OutputGeometry {
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    }

    fn kwin_query(arguments: &[&str]) -> Option<String> {
        for binary in ["qdbus6", "qdbus"] {
            let Ok(output) = Command::new(binary).args(arguments).output() else {
                continue;
            };
            if output.status.success() {
                return String::from_utf8(output.stdout).ok();
            }
        }
        None
    }

    pub fn active_output() -> Option<String> {
        if let Some(output) = kwin_query(&[
            "org.kde.KWin",
            "/KWin",
            "org.kde.KWin.activeOutputName",
        ]) {
            let name = output.trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
        crate::hyprland::active_output()
    }

    fn parse_output_geometry(info: &str, output: &str) -> Option<OutputGeometry> {
        let mut current = None;
        for line in info.lines() {
            let line = line.trim();
            if let Some(name) = line.strip_prefix("Name:") {
                current = Some(name.trim());
            } else if line.starts_with("Geometry:") && current == Some(output) {
                let rest = line.trim_start_matches("Geometry:").trim();
                let values: Vec<&str> = rest.split(|c| c == ',' || c == 'x').collect();
                if values.len() != 4 {
                    return None;
                }
                return Some(OutputGeometry {
                    x: values[0].trim().parse().ok()?,
                    y: values[1].trim().parse().ok()?,
                    width: values[2].trim().parse().ok()?,
                    height: values[3].trim().parse().ok()?,
                });
            }
        }
        None
    }

    fn output_geometry(output: &str) -> Option<OutputGeometry> {
        if let Some(info) =
            kwin_query(&["org.kde.KWin", "/KWin", "org.kde.KWin.supportInformation"])
        {
            if let Some(geometry) = parse_output_geometry(&info, output) {
                return Some(geometry);
            }
        }
        let (x, y, width, height) = crate::hyprland::output_geometry(output)?;
        Some(OutputGeometry {
            x,
            y,
            width,
            height,
        })
    }

    fn select_monitor(window: &tauri::WebviewWindow, output: &str) -> bool {
        let Some(display) = gtk::gdk::Display::default() else {
            return false;
        };
        let Some(geometry) = output_geometry(output) else {
            return false;
        };
        let Ok(gtk_window) = window.gtk_window() else {
            return false;
        };
        let raw_window = <gtk::Window as gtk::glib::translate::ToGlibPtr<
            '_,
            *mut gtk::ffi::GtkWindow,
        >>::to_glib_none(gtk_window.upcast_ref::<gtk::Window>());
        let window_ptr = raw_window.0 as *mut c_void;
        for index in 0..display.n_monitors() {
            let Some(monitor) = display.monitor(index) else {
                continue;
            };
            let rect = monitor.geometry();
            if rect.x() != geometry.x
                || rect.y() != geometry.y
                || rect.width() != geometry.width
                || rect.height() != geometry.height
            {
                continue;
            }
            let raw_monitor = <gtk::gdk::Monitor as gtk::glib::translate::ToGlibPtr<
                '_,
                *mut gtk::gdk::ffi::GdkMonitor,
            >>::to_glib_none(&monitor);
            unsafe {
                gtk_layer_set_monitor(window_ptr, raw_monitor.0 as *mut c_void);
            }
            return true;
        }
        false
    }

    pub fn select_output(window: &tauri::WebviewWindow, output: Option<&str>) -> bool {
        let Some(output) = output else {
            return false;
        };
        if !super::active() {
            return false;
        }
        select_monitor(window, output)
    }

    pub fn prepare(window: &tauri::WebviewWindow) -> bool {
        let Some(display) = gtk::gdk::Display::default() else {
            return false;
        };
        if !display.backend().is_wayland() {
            return false;
        }
        let Ok(gtk_window) = window.gtk_window() else {
            return false;
        };
        let raw = <gtk::Window as gtk::glib::translate::ToGlibPtr<
            '_,
            *mut gtk::ffi::GtkWindow,
        >>::to_glib_none(gtk_window.upcast_ref::<gtk::Window>());
        let window_ptr = raw.0 as *mut c_void;
        unsafe {
            if gtk_layer_is_supported() == 0 {
                return false;
            }
            gtk_layer_init_for_window(window_ptr);
            gtk_layer_set_namespace(window_ptr, c"auera-overlay-menu".as_ptr());
            gtk_layer_set_layer(window_ptr, LAYER_OVERLAY);
            gtk_layer_set_keyboard_mode(window_ptr, KEYBOARD_EXCLUSIVE);
            gtk_layer_set_exclusive_zone(window_ptr, 0);
            for edge in 0..4 {
                gtk_layer_set_anchor(window_ptr, edge, 1);
            }
            if let Some(monitor) = display.primary_monitor().or_else(|| display.monitor(0)) {
                let raw = <gtk::gdk::Monitor as gtk::glib::translate::ToGlibPtr<
                    '_,
                    *mut gtk::gdk::ffi::GdkMonitor,
                >>::to_glib_none(&monitor);
                gtk_layer_set_monitor(window_ptr, raw.0 as *mut c_void);
            }
        }
        super::set_active(true);
        true
    }
}

fn set_active(value: bool) {
    ACTIVE.store(value, Ordering::Relaxed);
}
