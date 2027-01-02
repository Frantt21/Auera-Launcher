use std::process::Command;

use crate::config::WindowCorners;

pub const OVERLAY_HANDLE: &str = "__auera_overlay_menu_bind";
pub const SCREENSHOT_HANDLE: &str = "__auera_screenshot_bind";

pub enum BindOutcome {
    Added,
    Existing,
}

pub fn available() -> bool {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")
        .map(|value| !value.is_empty())
        .unwrap_or(false)
    {
        return true;
    }
    std::env::var("XDG_CURRENT_DESKTOP")
        .map(|value| value.to_ascii_lowercase().contains("hyprland"))
        .unwrap_or(false)
}

pub fn launch_command(flag: &str) -> Result<String, String> {
    let executable = std::env::current_exe()
        .map_err(|error| format!("No se encontró el ejecutable de Auera: {error}"))?;
    Ok(format!("{} {flag}", shell_quote(&executable.to_string_lossy())))
}

pub fn active_output() -> Option<String> {
    if !available() {
        return None;
    }
    let monitors = monitors().ok()?;
    if let Some(monitor) = monitors
        .iter()
        .find(|monitor| monitor.get("focused").and_then(|value| value.as_bool()) == Some(true))
    {
        return monitor
            .get("name")
            .and_then(|value| value.as_str())
            .map(str::to_string);
    }
    let raw = hyprctl(&["activewindow", "-j"]).ok()?;
    let active: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let id = active.get("monitor").and_then(|value| value.as_i64())?;
    monitors
        .iter()
        .find(|monitor| monitor.get("id").and_then(|value| value.as_i64()) == Some(id))
        .and_then(|monitor| monitor.get("name"))
        .and_then(|value| value.as_str())
        .map(str::to_string)
}

pub fn output_geometry(output: &str) -> Option<(i32, i32, i32, i32)> {
    if !available() {
        return None;
    }
    let monitors = monitors().ok()?;
    let monitor = monitors
        .iter()
        .find(|monitor| monitor.get("name").and_then(|value| value.as_str()) == Some(output))?;
    let x = monitor.get("x").and_then(|value| value.as_i64())? as i32;
    let y = monitor.get("y").and_then(|value| value.as_i64())? as i32;
    let width = monitor.get("width").and_then(|value| value.as_i64())? as f64;
    let height = monitor.get("height").and_then(|value| value.as_i64())? as f64;
    let scale = monitor
        .get("scale")
        .and_then(|value| value.as_f64())
        .filter(|scale| *scale > 0.0)
        .unwrap_or(1.0);
    let mut width = (width / scale).round() as i32;
    let mut height = (height / scale).round() as i32;
    let transform = monitor
        .get("transform")
        .and_then(|value| value.as_u64())
        .unwrap_or(0);
    if matches!(transform, 1 | 3 | 5 | 7) {
        std::mem::swap(&mut width, &mut height);
    }
    Some((x, y, width, height))
}

pub fn bind(
    handle: &str,
    keys: &str,
    modmask: u64,
    key: &str,
    command: &str,
) -> Result<BindOutcome, String> {
    if !available() {
        return Err("Hyprland no está disponible".into());
    }
    if !valid_handle(handle) {
        return Err("Identificador de atajo de Hyprland no válido".into());
    }
    unbind(handle)?;
    if key_is_bound(modmask, key)? {
        return Ok(BindOutcome::Existing);
    }
    let code = format!(
        "_G.{handle} = hl.bind({}, hl.dsp.exec_cmd({})); return 'ok'",
        lua_quote(keys),
        lua_quote(command),
    );
    hyprctl(&["repl", &code])?;
    Ok(BindOutcome::Added)
}

pub fn unbind(handle: &str) -> Result<(), String> {
    if !available() || !valid_handle(handle) {
        return Ok(());
    }
    let code = format!(
        "if _G.{handle} then _G.{handle}:unbind(); _G.{handle} = nil end; return 'ok'"
    );
    hyprctl(&["repl", &code]).map(|_| ())
}

pub fn release_all() {
    if !available() {
        return;
    }
    let _ = unbind(OVERLAY_HANDLE);
    let _ = unbind(SCREENSHOT_HANDLE);
}

/// Fuerza el redondeo del compositor a 0 cuando Auera dibuja sus propias
/// esquinas, para que el radio final sea exactamente el de la app.
pub fn apply_window_corners(mode: WindowCorners) {
    if !available() {
        return;
    }
    let compositor_rounding = !matches!(mode, WindowCorners::Wm);
    let code = format!(
        "local r = _G.__auera_corner_rule; \
         if not r then \
           r = hl.window_rule({{ name = \"auera-corners\", match = {{ class = \"^auera$\" }}, rounding = 0, enabled = false }}); \
           _G.__auera_corner_rule = r; \
         end; \
         r:set_enabled({}); return 'ok'",
        if compositor_rounding { "true" } else { "false" }
    );
    let _ = hyprctl(&["repl", &code]);
}

fn valid_handle(handle: &str) -> bool {
    !handle.is_empty()
        && handle
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        && !handle.chars().next().map(|ch| ch.is_ascii_digit()).unwrap_or(true)
}

fn key_is_bound(modmask: u64, key: &str) -> Result<bool, String> {
    let raw = hyprctl(&["binds", "-j"])?;
    let binds: Vec<serde_json::Value> =
        serde_json::from_str(&raw).map_err(|error| format!("Respuesta de hyprctl no válida: {error}"))?;
    Ok(binds.iter().any(|bind| {
        bind.get("modmask").and_then(|value| value.as_u64()) == Some(modmask)
            && bind
                .get("key")
                .and_then(|value| value.as_str())
                .map(|bound| bound.eq_ignore_ascii_case(key))
                .unwrap_or(false)
    }))
}

fn monitors() -> Result<Vec<serde_json::Value>, String> {
    let raw = hyprctl(&["monitors", "-j"])?;
    serde_json::from_str(&raw).map_err(|error| format!("Respuesta de hyprctl no válida: {error}"))
}

fn hyprctl(arguments: &[&str]) -> Result<String, String> {
    let output = Command::new("hyprctl")
        .args(arguments)
        .output()
        .map_err(|error| format!("No se pudo ejecutar hyprctl: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        return Err(if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            format!("hyprctl terminó con {}", output.status)
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn lua_quote(value: &str) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => quoted.push_str("\\\\"),
            '"' => quoted.push_str("\\\""),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            ch if ch.is_control() => quoted.push_str(&format!("\\x{:02x}", ch as u32)),
            ch => quoted.push(ch),
        }
    }
    quoted.push('"');
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comillas_de_shell_soportan_espacios_y_apostrofes() {
        assert_eq!(
            shell_quote("/run/Disco Local/Auera's/auera"),
            "'/run/Disco Local/Auera'\\''s/auera'"
        );
    }

    #[test]
    fn comillas_de_lua_escapan_controles() {
        assert_eq!(lua_quote("a\"b\\c\nd"), "\"a\\\"b\\\\c\\nd\"");
        assert_eq!(lua_quote("x\ty"), "\"x\\ty\"");
    }

    #[test]
    fn identificadores_de_hyprland_validos() {
        assert!(valid_handle("__auera_overlay_menu_bind"));
        assert!(!valid_handle(""));
        assert!(!valid_handle("1abc"));
        assert!(!valid_handle("a-b"));
    }
}
