use tauri::AppHandle;

#[cfg(not(target_os = "linux"))]
use tauri_plugin_autostart::ManagerExt;

pub const AUTOSTART_ARG: &str = "--autostart";

pub fn is_enabled(app: &AppHandle) -> Result<bool, String> {
    #[cfg(target_os = "linux")]
    {
        let _ = app;
        linux::is_enabled()
    }
    #[cfg(not(target_os = "linux"))]
    {
        app.autolaunch()
            .is_enabled()
            .map_err(|error| error.to_string())
    }
}

pub fn enable(app: &AppHandle) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let _ = app;
        linux::enable()
    }
    #[cfg(not(target_os = "linux"))]
    {
        app.autolaunch().enable().map_err(|error| error.to_string())
    }
}

pub fn disable(app: &AppHandle) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let _ = app;
        linux::disable()
    }
    #[cfg(not(target_os = "linux"))]
    {
        app.autolaunch().disable().map_err(|error| error.to_string())
    }
}

/// Rehace el registro si ya estaba activo. Así se corrige una ruta antigua
/// (por ejemplo, tras mover el AppImage o cambiar de compilación) y se añade
/// el argumento de arranque a los registros creados por versiones anteriores.
pub fn refresh(app: &AppHandle) {
    if is_enabled(app).unwrap_or(false) {
        let _ = enable(app);
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::AUTOSTART_ARG;
    use std::{env, fs, path::PathBuf};

    pub fn is_enabled() -> Result<bool, String> {
        Ok(desktop_path().is_file())
    }

    pub fn enable() -> Result<(), String> {
        let path = launch_path()?;
        let path = path
            .to_str()
            .ok_or_else(|| "La ruta de Auera no es UTF-8".to_string())?;
        let desktop = desktop_path();
        if let Some(dir) = desktop.parent() {
            fs::create_dir_all(dir).map_err(|error| error.to_string())?;
        }
        fs::write(&desktop, desktop_entry_data(path)).map_err(|error| error.to_string())
    }

    pub fn disable() -> Result<(), String> {
        let desktop = desktop_path();
        match fs::remove_file(desktop) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }

    fn desktop_path() -> PathBuf {
        dirs::config_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("autostart")
            .join("Auera.desktop")
    }

    fn launch_path() -> Result<PathBuf, String> {
        let raw = env::var_os("APPIMAGE")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| env::current_exe().ok())
            .ok_or_else(|| "No se pudo obtener la ruta de Auera".to_string())?;
        let path = raw.canonicalize().unwrap_or(raw);
        if !path.is_absolute() {
            return Err("La ruta de Auera no es absoluta".into());
        }
        Ok(path)
    }

    fn desktop_entry_data(path: &str) -> String {
        format!(
            "[Desktop Entry]\n\
             Type=Application\n\
             Version=1.0\n\
             Name=Auera\n\
             Comment=Auera startup script\n\
             Exec={} {AUTOSTART_ARG}\n\
             StartupNotify=false\n\
             Terminal=false\n\
             Hidden=false\n\
             X-GNOME-Autostart-enabled=true\n",
            quote_exec(path)
        )
    }

    fn quote_exec(value: &str) -> String {
        let needs_quotes = value.is_empty()
            || value
                .chars()
                .any(|c| " \t\n\r\"'\\><~|&;$*?#()`".contains(c));
        if !needs_quotes {
            return value.replace('%', "%%");
        }
        let mut quoted = String::from("\"");
        for c in value.chars() {
            match c {
                '\\' => quoted.push_str("\\\\\\\\"),
                '"' | '`' | '$' => {
                    quoted.push_str("\\\\");
                    quoted.push(c);
                }
                '\n' => quoted.push_str("\\n"),
                '\t' => quoted.push_str("\\t"),
                '\r' => quoted.push_str("\\r"),
                '%' => quoted.push_str("%%"),
                _ => quoted.push(c),
            }
        }
        quoted.push('"');
        quoted
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn entrada_escapa_rutas_con_espacios_y_porcentajes() {
            let data = desktop_entry_data("/run/media/fran/Disco Local SSD/Auera_100%.AppImage");
            assert!(data.contains(
                "Exec=\"/run/media/fran/Disco Local SSD/Auera_100%%.AppImage\" --autostart\n"
            ));
            assert!(data.ends_with('\n'));
            assert!(data.contains("X-GNOME-Autostart-enabled=true"));
        }

        #[test]
        fn exec_escapa_comillas_dolares_y_barras() {
            assert_eq!(
                quote_exec(r#"a"b\c$d`e"#),
                r#""a\\"b\\\\c\\$d\\`e""#
            );
            assert_eq!(quote_exec("--profile=work"), "--profile=work");
            assert_eq!(quote_exec(""), "\"\"");
        }
    }
}
