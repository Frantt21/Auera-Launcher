use std::path::Path;

fn main() {
    load_env(Path::new("../.env"));
    #[cfg(target_os = "linux")]
    build_gtk_layer_shell();
    tauri_build::build()
}

#[cfg(target_os = "linux")]
fn build_gtk_layer_shell() {
    let root = Path::new("third_party/gtk-layer-shell");
    println!("cargo:rerun-if-changed={}", root.display());
    let gtk = pkg_config::Config::new()
        .probe("gtk+-3.0")
        .expect("gtk+-3.0 es necesario para gtk-layer-shell");
    let wayland = pkg_config::Config::new()
        .probe("wayland-client")
        .expect("wayland-client es necesario para gtk-layer-shell");
    let mut build = cc::Build::new();
    build
        .include(root.join("include"))
        .include(root.join("src"))
        .include(root.join("gtk-priv/h"))
        .include(root.join("protocol"))
        .define("GTK_LAYER_SHELL_MAJOR", Some("0"))
        .define("GTK_LAYER_SHELL_MINOR", Some("10"))
        .define("GTK_LAYER_SHELL_MICRO", Some("1"))
        .flag_if_supported("-Wno-deprecated-declarations")
        .flag_if_supported("-Wno-unused-parameter")
        .flag_if_supported("-Wno-missing-field-initializers");
    for path in gtk.include_paths.iter().chain(wayland.include_paths.iter()) {
        build.include(path);
    }
    for source in [
        "api.c",
        "gtk-wayland.c",
        "custom-shell-surface.c",
        "layer-surface.c",
        "xdg-popup-surface.c",
        "xdg-toplevel-surface.c",
        "gtk-priv-access.c",
        "simple-conversions.c",
    ] {
        build.file(root.join("src").join(source));
    }
    build.file(root.join("protocol/wlr-layer-shell-unstable-v1-protocol.c"));
    build.file(root.join("protocol/xdg-shell-protocol.c"));
    build.compile("gtk_layer_shell");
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
