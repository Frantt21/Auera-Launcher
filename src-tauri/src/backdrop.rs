use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::config;

/// Lado máximo del fondo cacheado. Los héroes de Steam pueden ser 3840×1240 y
/// en pantallas HiDPI el fondo se pinta a más de 1600 px, así que recortar a
/// 1600 lo dejaba visiblemente blando. Mantener el 4K evita ese reescalado.
const MAX_SIDE: u32 = 3840;
const QUALITY: u8 = 90;
/// Cambiar el proceso de generación invalida las cachés anteriores.
const VERSION: u32 = 2;

/// El nombre incluye una huella del arte de origen: al cambiar el banner cambia
/// la ruta y el frontend no reutiliza la imagen vieja de su caché.
pub fn cache_path(id: &str, source: &Path) -> PathBuf {
    let folder = config::data_dir().join("backdrops");
    folder.join(format!("{}-v{VERSION}-{:016x}.jpg", slug(id), fingerprint(source)))
}

fn fingerprint(source: &Path) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut push = |bytes: &[u8]| {
        for byte in bytes {
            hash ^= *byte as u64;
            hash = hash.wrapping_mul(0x100_0000_01b3);
        }
    };
    push(source.to_string_lossy().as_bytes());
    if let Ok(meta) = std::fs::metadata(source) {
        push(&meta.len().to_le_bytes());
        if let Ok(since) = meta.modified().and_then(|time| {
            time.duration_since(std::time::UNIX_EPOCH)
                .map_err(std::io::Error::other)
        }) {
            push(&since.as_millis().to_le_bytes());
        }
    }
    hash
}

/// Nombre corto y estable: ids de carpeta pueden superar el límite del sistema de archivos.
fn slug(id: &str) -> String {
    let short: String = id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(48)
        .collect();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in id.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    format!("{short}-{hash:016x}")
}

/// Reduce el arte original y lo guarda para reutilizarlo entre arranques.
pub fn generate(id: &str, source: &Path) -> Option<PathBuf> {
    let path = cache_path(id, source);
    if path.is_file() {
        return Some(path);
    }
    encode(source, &path).then_some(path)
}

/// Escribe el JPEG reducido. `DynamicImage::save` falla con una ruta temporal
/// sin extensión conocida, así que el codificador va explícito.
fn encode(source: &Path, path: &Path) -> bool {
    // El arte descargado puede tener una extensión heredada o incorrecta;
    // manda el contenido real de la imagen.
    let Ok(reader) = image::ImageReader::open(source) else {
        return false;
    };
    let Ok(reader) = reader.with_guessed_format() else {
        return false;
    };
    let Ok(image) = reader.decode() else {
        return false;
    };
    let (width, height) = (image.width(), image.height());
    let longest = width.max(height);
    let resized = if longest > MAX_SIDE {
        let scale = MAX_SIDE as f32 / longest as f32;
        image.resize(
            ((width as f32 * scale).round() as u32).max(1),
            ((height as f32 * scale).round() as u32).max(1),
            image::imageops::FilterType::Lanczos3,
        )
    } else {
        image
    };

    let Some(folder) = path.parent() else {
        return false;
    };
    if std::fs::create_dir_all(folder).is_err() {
        return false;
    }
    // Escritura atómica y con nombre único: nadie debe leer un JPEG a medio
    // escribir ni chocar con otro hilo generando el mismo fondo.
    let temp = temp_path(path);
    let Ok(file) = std::fs::File::create(&temp) else {
        return false;
    };
    let mut writer = std::io::BufWriter::new(file);
    let encoded = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, QUALITY)
        .encode_image(&resized.to_rgb8())
        .is_ok()
        && writer.flush().is_ok();
    drop(writer);
    if encoded && std::fs::rename(&temp, path).is_ok() {
        true
    } else {
        let _ = std::fs::remove_file(&temp);
        false
    }
}

/// Borra todos los fondos de ese juego, incluidos los de artes anteriores.
pub fn invalidate(id: &str) {
    let prefix = format!("{}-", slug(id));
    let Ok(entries) = std::fs::read_dir(config::data_dir().join("backdrops")) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(&prefix) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn temp_path(path: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    path.with_extension(format!("{unique}.tmp"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escribe_un_jpeg_reducido() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/backdrop-test");
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("origen.png");
        image::RgbImage::from_pixel(4000, 800, image::Rgb([30, 60, 120]))
            .save(&source)
            .unwrap();
        let target = dir.join("copia.jpg");
        let _ = std::fs::remove_file(&target);

        assert!(encode(&source, &target));
        assert!(target.is_file());
        let written = image::open(&target).unwrap();
        assert!(written.width().max(written.height()) <= MAX_SIDE);
    }

    #[test]
    fn regenera_el_fondo_al_cambiar_el_arte() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/backdrop-test");
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        std::env::set_var("XDG_DATA_HOME", &data);
        let a = dir.join("banner-a.png");
        let b = dir.join("banner-b.png");
        image::RgbImage::from_pixel(80, 40, image::Rgb([10, 20, 30]))
            .save(&a)
            .unwrap();
        image::RgbImage::from_pixel(80, 40, image::Rgb([200, 20, 30]))
            .save(&b)
            .unwrap();

        let first = generate("steam:1", &a).unwrap();
        let second = generate("steam:1", &b).unwrap();
        assert_ne!(first, second);
        assert!(first.is_file() && second.is_file());
        assert_eq!(generate("steam:1", &a).unwrap(), first);
    }

    #[test]
    fn el_fondo_depende_del_arte_de_origen() {
        let a = cache_path("steam:1", Path::new("/juegos/a.png"));
        let b = cache_path("steam:1", Path::new("/juegos/b.png"));
        assert_ne!(a, b);
        assert_eq!(a.extension().and_then(|e| e.to_str()), Some("jpg"));
    }

    #[test]
    fn acepta_una_imagen_con_extension_incorrecta() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/backdrop-test");
        std::fs::create_dir_all(&dir).unwrap();
        let jpeg = dir.join("real.jpg");
        image::RgbImage::from_pixel(80, 40, image::Rgb([40, 80, 120]))
            .save(&jpeg)
            .unwrap();
        let wrong = dir.join("equivocada.png");
        std::fs::copy(&jpeg, &wrong).unwrap();
        let target = dir.join("desde-extension-incorrecta.jpg");
        let _ = std::fs::remove_file(&target);

        assert!(encode(&wrong, &target));
        assert!(target.is_file());
    }
}
