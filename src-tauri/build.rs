use std::path::Path;

fn main() {
    load_env(Path::new("../.env"));
    tauri_build::build()
}

/// Expone las claves de `.env` como variables de compilación (`env!`).
fn load_env(path: &Path) {
    println!("cargo:rerun-if-changed={}", path.display());
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        println!(
            "cargo:rustc-env={}={}",
            key.trim(),
            value.trim().trim_matches('"')
        );
    }
}
