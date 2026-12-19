use std::collections::BTreeSet;

const GUIDE_KEY: &str = "Controller_CheckGuideButton";

pub fn steam_running() -> bool {
    #[cfg(target_os = "linux")]
    {
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return false;
        };
        for entry in entries.flatten() {
            let comm = std::fs::read_to_string(entry.path().join("comm")).unwrap_or_default();
            let comm = comm.trim();
            if comm == "steam" || comm == "steamwebhelper" {
                return true;
            }
        }
        false
    }
    #[cfg(target_os = "windows")]
    {
        let mut command = std::process::Command::new("tasklist");
        command.arg("/NH");
        crate::process::hide_console(&mut command);
        let Ok(output) = command.output() else {
            return false;
        };
        let text = String::from_utf8_lossy(&output.stdout).to_lowercase();
        text.contains("steam.exe") || text.contains("steamwebhelper.exe")
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        false
    }
}

pub fn set_guide_focus(enabled: bool) -> Result<usize, String> {
    if steam_running() {
        return Err("steam_running".into());
    }
    let value = if enabled { "1" } else { "0" };
    let mut paths = BTreeSet::new();
    for root in crate::scan::steam_roots() {
        let entries = match std::fs::read_dir(root.join("userdata")) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path().join("config/localconfig.vdf");
            if path.is_file() {
                paths.insert(std::fs::canonicalize(&path).unwrap_or(path));
            }
        }
    }
    if paths.is_empty() {
        return Err("No se encontró la configuración de Steam. Abre Steam e inicia sesión una vez.".into());
    }

    let mut changed = 0;
    for path in paths {
        let raw = std::fs::read_to_string(&path)
            .map_err(|error| format!("No se pudo leer {}: {error}", path.display()))?;
        let patched = patch_localconfig(&raw, value)
            .ok_or_else(|| format!("Formato no reconocido: {}", path.display()))?;
        if patched != raw {
            std::fs::write(&path, patched)
                .map_err(|error| format!("No se pudo escribir {}: {error}", path.display()))?;
            changed += 1;
        }
    }
    Ok(changed)
}

fn patch_localconfig(raw: &str, value: &str) -> Option<String> {
    if let Some((start, end)) = root_value_range(raw, GUIDE_KEY) {
        let mut out = String::with_capacity(raw.len() + value.len());
        out.push_str(&raw[..start]);
        out.push_str(value);
        out.push_str(&raw[end..]);
        return Some(out);
    }

    let pos = root_open(raw)?;
    let newline = if raw.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = String::with_capacity(raw.len() + GUIDE_KEY.len() + value.len() + 16);
    out.push_str(&raw[..pos]);
    out.push_str(newline);
    out.push_str("\t\t\"");
    out.push_str(GUIDE_KEY);
    out.push_str("\"\t\t\"");
    out.push_str(value);
    out.push('"');
    out.push_str(&raw[pos..]);
    Some(out)
}

fn root_value_range(raw: &str, key: &str) -> Option<(usize, usize)> {
    let bytes = raw.as_bytes();
    let mut i = root_open(raw)?;
    loop {
        skip_ws(bytes, &mut i);
        if bytes.get(i) != Some(&b'"') {
            return None;
        }
        let (key_start, key_end, next) = quoted(raw, i)?;
        i = next;
        skip_ws(bytes, &mut i);
        match bytes.get(i) {
            Some(b'{') => skip_braced(raw, &mut i)?,
            Some(b'"') => {
                let (value_start, value_end, after) = quoted(raw, i)?;
                if &raw[key_start..key_end] == key {
                    return Some((value_start, value_end));
                }
                i = after;
            }
            _ => return None,
        }
    }
}

fn skip_braced(raw: &str, i: &mut usize) -> Option<()> {
    let bytes = raw.as_bytes();
    let mut depth = 0i32;
    while *i < bytes.len() {
        if bytes[*i] == b'/' && bytes.get(*i + 1) == Some(&b'/') {
            skip_comment(bytes, i);
            continue;
        }
        if bytes[*i] == b'"' {
            let (_, _, next) = quoted(raw, *i)?;
            *i = next;
            continue;
        }
        match bytes[*i] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    *i += 1;
                    return Some(());
                }
            }
            _ => {}
        }
        *i += 1;
    }
    None
}

fn root_open(raw: &str) -> Option<usize> {
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') {
            skip_comment(bytes, &mut i);
            continue;
        }
        if bytes[i] == b'"' {
            let (_, _, next) = quoted(raw, i)?;
            i = next;
            continue;
        }
        if bytes[i] == b'{' {
            return Some(i + 1);
        }
        i += 1;
    }
    None
}

fn quoted(raw: &str, start: usize) -> Option<(usize, usize, usize)> {
    let bytes = raw.as_bytes();
    let mut i = start + 1;
    let mut escaped = false;
    while i < bytes.len() {
        let byte = bytes[i];
        if escaped {
            escaped = false;
        } else if byte == b'\\' {
            escaped = true;
        } else if byte == b'"' {
            return Some((start + 1, i, i + 1));
        }
        i += 1;
    }
    None
}

fn skip_ws(bytes: &[u8], i: &mut usize) {
    loop {
        while *i < bytes.len() && bytes[*i].is_ascii_whitespace() {
            *i += 1;
        }
        if bytes.get(*i) == Some(&b'/') && bytes.get(*i + 1) == Some(&b'/') {
            skip_comment(bytes, i);
            continue;
        }
        break;
    }
}

fn skip_comment(bytes: &[u8], i: &mut usize) {
    *i += 2;
    while *i < bytes.len() && bytes[*i] != b'\n' {
        *i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_root_value() {
        let raw = "\"UserLocalConfigStore\"\n{\n\t\"AppUserConfigs\"\n\t{\n\t\t\"x\"\t\t\"1\"\n\t}\n\t\"Controller_CheckGuideButton\"\t\t\"1\"\n}\n";
        let patched = patch_localconfig(raw, "0").unwrap();
        assert!(patched.contains("\"Controller_CheckGuideButton\"\t\t\"0\""));
        assert!(!patched.contains("\"Controller_CheckGuideButton\"\t\t\"1\""));
    }

    #[test]
    fn inserts_root_value() {
        let raw = "\"UserLocalConfigStore\"\n{\n\t\"AppUserConfigs\"\n\t{\n\t\t\"x\"\t\t\"1\"\n\t}\n}\n";
        let patched = patch_localconfig(raw, "0").unwrap();
        let parsed = crate::vdf::parse(&patched).unwrap();
        let root = parsed.map("UserLocalConfigStore").unwrap();
        assert_eq!(root.str(GUIDE_KEY), Some("0"));
    }

    #[test]
    fn ignores_nested_value() {
        let raw = "\"UserLocalConfigStore\"\n{\n\t\"System\"\n\t{\n\t\t\"Controller_CheckGuideButton\"\t\t\"1\"\n\t}\n}\n";
        let patched = patch_localconfig(raw, "0").unwrap();
        let parsed = crate::vdf::parse(&patched).unwrap();
        let root = parsed.map("UserLocalConfigStore").unwrap();
        assert_eq!(root.str(GUIDE_KEY), Some("0"));
    }

    #[test]
    fn keeps_other_content() {
        let raw = "\"UserLocalConfigStore\"\n{\n\t\"Controller_CheckGuideButton\"\t\t\"1\"\n\t\"Other\"\t\t\"value\"\n}\n";
        let patched = patch_localconfig(raw, "0").unwrap();
        assert!(patched.contains("\"Other\"\t\t\"value\""));
    }
}
