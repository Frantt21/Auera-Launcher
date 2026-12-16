use std::path::{Path, PathBuf};
use std::time::Duration;

use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use image::{imageops::FilterType, Rgba, RgbaImage};

use crate::config;

const MAGIC: u32 = 0x5245_5541;
const VERSION: u32 = 1;
const WIDTH: f32 = 420.0;
const HEIGHT: f32 = 88.0;

pub struct LayerConfig {
    pub dir: PathBuf,
    pub socket: PathBuf,
    pub gl_library: PathBuf,
}

pub fn prepare(app: &tauri::AppHandle, game_id: &str) -> Result<LayerConfig, String> {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (app, game_id);
        return Err("El overlay de capturas solo está disponible en Linux".into());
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
        Ok(LayerConfig {
            dir,
            socket,
            gl_library: gl_runtime,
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

pub fn send_toast(
    socket: &Path,
    title: &str,
    message: &str,
    image: Option<&Path>,
    scale: f32,
) -> Result<(), String> {
    #[cfg(not(unix))]
    {
        let _ = (socket, title, message, image, scale);
        return Err("El socket del overlay no está disponible en este sistema".into());
    }

    #[cfg(unix)]
    {
        use std::io::{Read, Write};
        use std::os::unix::net::UnixStream;

        let scale = scale.clamp(1.0, 3.0);
        let rgba = toast_image(title, message, image, scale)?;
        let (width, height) = rgba.dimensions();
        let data = rgba.into_raw();
        let mut header = [0_u8; 28];
        header[0..4].copy_from_slice(&MAGIC.to_le_bytes());
        header[4..8].copy_from_slice(&VERSION.to_le_bytes());
        header[8..12].copy_from_slice(&width.to_le_bytes());
        header[12..16].copy_from_slice(&height.to_le_bytes());
        header[16..20].copy_from_slice(&3500_u32.to_le_bytes());
        header[20..24].copy_from_slice(&(data.len() as u32).to_le_bytes());
        header[24..28].copy_from_slice(&scale.to_le_bytes());

        let mut stream = None;
        for _ in 0..40 {
            match UnixStream::connect(socket) {
                Ok(value) => {
                    stream = Some(value);
                    break;
                }
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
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
            .and_then(|_| stream.write_all(&data))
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

pub fn toast_image(
    title: &str,
    message: &str,
    image: Option<&Path>,
    scale: f32,
) -> Result<RgbaImage, String> {
    let scale = scale.clamp(1.0, 3.0);
    let width = (WIDTH * scale).round() as u32;
    let height = (HEIGHT * scale).round() as u32;
    let mut canvas = RgbaImage::from_pixel(width, height, Rgba([0, 0, 0, 0]));
    let radius = 18.0 * scale;
    draw_round_rect(
        &mut canvas,
        0.0,
        0.0,
        width as f32,
        height as f32,
        radius,
        [255, 255, 255, 28],
    );
    draw_round_rect(
        &mut canvas,
        1.0,
        1.0,
        width as f32 - 2.0,
        height as f32 - 2.0,
        (radius - 1.0).max(0.0),
        [26, 26, 30, 242],
    );

    let regular = load_font(false)?;
    let bold = load_font(true)?;
    let padding = 16.0 * scale;
    let thumb_size = 54.0 * scale;
    let mut text_x = padding + 5.0 * scale + 12.0 * scale;
    if let Some(path) = image {
        if let Ok(source) = image::open(path) {
            let thumb = source
                .resize_to_fill(thumb_size as u32, thumb_size as u32, FilterType::Triangle)
                .to_rgba8();
            let x = padding;
            let y = (height as f32 - thumb_size) * 0.5;
            draw_round_rect(
                &mut canvas,
                x - 1.0,
                y - 1.0,
                thumb_size + 2.0,
                thumb_size + 2.0,
                9.0 * scale,
                [255, 255, 255, 34],
            );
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
            text_x = padding + thumb_size + 12.0 * scale;
        }
    } else {
        draw_round_rect(
            &mut canvas,
            padding,
            22.0 * scale,
            3.0 * scale,
            44.0 * scale,
            1.5 * scale,
            [230, 80, 60, 255],
        );
    }

    let max_width = (width as f32 - text_x - padding).max(1.0);
    let title = if title.trim().is_empty() {
        "Captura guardada"
    } else {
        title.trim()
    };
    draw_text(
        &mut canvas,
        &bold,
        title,
        text_x,
        32.0 * scale,
        14.0 * scale,
        [246, 246, 250, 255],
        max_width,
    );
    draw_text(
        &mut canvas,
        &regular,
        message.trim(),
        text_x,
        54.0 * scale,
        12.0 * scale,
        [168, 168, 178, 255],
        max_width,
    );
    Ok(canvas)
}

fn load_font(bold: bool) -> Result<FontVec, String> {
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
        if let Ok(bytes) = std::fs::read(path) {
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
        let image = toast_image("Captura guardada", "Hollow Knight", None, 2.0).unwrap();
        assert_eq!(image.dimensions(), (840, 176));
        assert!(image.pixels().any(|pixel| pixel[3] > 0));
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
}
