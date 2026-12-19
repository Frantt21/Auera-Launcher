use std::path::{Path, PathBuf};

use serde_json::Value;

use super::client;
use crate::scan::normalize;

const BASE: &str = "https://api.rawg.io/api";
/// Capturas por juego: bastan para el carrusel y son ligeras de descargar.
const LIMIT: usize = 6;
/// Marca un juego sin capturas para no repetir la consulta en cada visita.
const EMPTY: &str = ".none";
const EMPTY_BACKGROUND: &str = ".none-background";

fn slug(game_id: &str) -> String {
    game_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

pub fn cache_dir(game_id: &str) -> PathBuf {
    crate::config::data_dir().join("shots").join(slug(game_id))
}

pub fn background_dir(game_id: &str) -> PathBuf {
    crate::config::data_dir().join("backgrounds").join(slug(game_id))
}

/// Fondo real de RAWG. Se guarda aparte de las capturas del carrusel.
pub struct Background {
    pub path: PathBuf,
    pub rawg_id: Option<u32>,
    pub url: Option<String>,
}

/// Ancho mínimo para aceptar un fondo de RAWG. Si el `background_image` es una
/// miniatura, se prueban las alternativas y las capturas; así no se pierde
/// resolución frente al arte de Steam.
const MIN_BACKGROUND_WIDTH: u32 = 1600;

/// Descarga el mejor fondo disponible de RAWG y lo cachea. El arte local queda
/// como último respaldo en el llamador.
pub fn background(game_id: &str, title: &str, known: Option<u32>) -> Option<Background> {
    let dir = background_dir(game_id);
    if dir.join(EMPTY_BACKGROUND).is_file() {
        return None;
    }
    if let Some(cached) = read_background(&dir) {
        return Some(cached);
    }

    let key = crate::config::rawg_key();
    if key.is_empty() {
        return None;
    }
    let http = client()?;
    let Some((rawg_id, urls)) = resolve_background(&http, key, title, known) else {
        mark_empty_background(&dir);
        return None;
    };

    let mut fallback: Option<(Fetched, String)> = None;
    for url in urls {
        let Some(image) = fetch_background(&http, &url) else {
            continue;
        };
        if image.width >= MIN_BACKGROUND_WIDTH {
            if let Some(path) = store_background(&dir, &image) {
                return Some(finish_background(&dir, rawg_id, path, url));
            }
        }
        if fallback
            .as_ref()
            .map(|(best, _): &(Fetched, String)| image.width > best.width)
            .unwrap_or(true)
        {
            fallback = Some((image, url));
        }
    }
    if let Some((image, url)) = fallback {
        if let Some(path) = store_background(&dir, &image) {
            return Some(finish_background(&dir, rawg_id, path, url));
        }
    }
    mark_empty_background(&dir);
    None
}

fn finish_background(dir: &Path, rawg_id: u32, path: PathBuf, url: String) -> Background {
    let _ = std::fs::write(dir.join("id"), rawg_id.to_string());
    let _ = std::fs::write(dir.join("url"), &url);
    Background {
        path,
        rawg_id: Some(rawg_id),
        url: Some(url),
    }
}

pub fn invalidate_background(game_id: &str) {
    let _ = std::fs::remove_dir_all(background_dir(game_id));
}

/// Fondos disponibles para el selector: `background_image`,
/// `background_image_additional` y capturas grandes.
pub fn background_assets(title: &str, known: Option<u32>) -> Vec<String> {
    let key = crate::config::rawg_key();
    if key.is_empty() {
        return Vec::new();
    }
    let Some(http) = client() else {
        return Vec::new();
    };
    let Some((_id, urls)) = resolve_background(&http, key, title, known) else {
        return Vec::new();
    };
    urls
}

/// Descarga una URL de fondo y la guarda como arte manual del juego.
pub fn download_background_to(
    url: &str,
    target: &Path,
) -> bool {
    let Some(http) = client() else {
        return false;
    };
    let Some(image) = fetch_background(&http, url) else {
        return false;
    };
    let Some(folder) = target.parent() else {
        return false;
    };
    if std::fs::create_dir_all(folder).is_err() {
        return false;
    }
    let temp = folder.join(".rawg-background.tmp");
    if std::fs::write(&temp, &image.bytes).is_err() {
        return false;
    }
    if std::fs::rename(&temp, target).is_ok() {
        true
    } else {
        let _ = std::fs::remove_file(&temp);
        false
    }
}

/// Tanda de capturas: `done` marca la última y `rawg_id` el juego de RAWG usado.
pub struct Batch {
    pub shots: Vec<PathBuf>,
    pub done: bool,
    pub rawg_id: Option<u32>,
}

/// Capturas del juego, descargadas la primera vez y servidas luego desde disco.
/// Cada captura se entrega en cuanto baja (en paralelo) y la última llamada
/// lleva `done`, para que la ficha pinte la primera sin esperar al resto.
/// Con un `rawg_id` ya conocido se salta la búsqueda por título.
pub fn screenshots(
    game_id: &str,
    title: &str,
    known: Option<u32>,
    mut emit: impl FnMut(Batch),
) {
    let dir = cache_dir(game_id);
    if let Some(cached) = read_cache(&dir) {
        emit(Batch {
            shots: cached,
            done: true,
            rawg_id: known,
        });
        return;
    }
    let key = crate::config::rawg_key();
    let Some(http) = (!key.is_empty()).then(client).flatten() else {
        emit(Batch {
            shots: Vec::new(),
            done: true,
            rawg_id: known,
        });
        return;
    };
    let Some((rawg_id, urls)) = resolve(&http, key, title, known) else {
        mark_empty(&dir);
        emit(Batch {
            shots: Vec::new(),
            done: true,
            rawg_id: known,
        });
        return;
    };

    let _ = std::fs::create_dir_all(&dir);
    let mut slots: Vec<Option<PathBuf>> = vec![None; urls.len().min(LIMIT)];
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        for (index, url) in urls.iter().take(LIMIT).enumerate() {
            let sender = sender.clone();
            let http = &http;
            let dir = &dir;
            scope.spawn(move || {
                let target = dir.join(format!("shot-{:02}.jpg", index + 1));
                let shot = (target.is_file() || download(http, url, &target)).then_some(target);
                let _ = sender.send((index, shot));
            });
        }
        drop(sender);
        let mut pending = slots.len();
        for (index, shot) in receiver {
            if let Some(path) = shot {
                slots[index] = Some(path);
            }
            pending -= 1;
            emit(Batch {
                shots: slots.clone().into_iter().flatten().collect(),
                done: pending == 0,
                rawg_id: Some(rawg_id),
            });
        }
    });
    if slots.iter().all(Option::is_none) {
        mark_empty(&dir);
    }
}

/// Ficheros ya descargados; `None` cuando hay que preguntar a la API.
fn read_cache(dir: &Path) -> Option<Vec<PathBuf>> {
    if dir.join(EMPTY).is_file() {
        return Some(Vec::new());
    }
    let mut shots: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("jpg"))
        .collect();
    shots.sort();
    (!shots.is_empty()).then_some(shots)
}

fn mark_empty(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(dir.join(EMPTY), b"");
}

fn mark_empty_background(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(dir.join(EMPTY_BACKGROUND), b"");
}

fn read_background(dir: &Path) -> Option<Background> {
    let path = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("jpg" | "jpeg" | "png" | "webp")
            )
        })?;
    let rawg_id = std::fs::read_to_string(dir.join("id"))
        .ok()
        .and_then(|value| value.trim().parse().ok());
    let url = std::fs::read_to_string(dir.join("url"))
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    Some(Background { path, rawg_id, url })
}

fn resolve_background(
    http: &reqwest::blocking::Client,
    key: &str,
    title: &str,
    known: Option<u32>,
) -> Option<(u32, Vec<String>)> {
    if let Some(id) = known {
        if let Some(urls) = candidate_urls(http, key, id) {
            return Some((id, urls));
        }
    }
    let id = find_game(http, key, title)?;
    candidate_urls(http, key, id).map(|urls| (id, urls))
}

fn candidate_urls(
    http: &reqwest::blocking::Client,
    key: &str,
    rawg_id: u32,
) -> Option<Vec<String>> {
    let body: Value = http
        .get(format!("{BASE}/games/{rawg_id}"))
        .query(&[("key", key)])
        .send()
        .ok()?
        .json()
        .ok()?;
    let mut urls: Vec<String> = ["background_image", "background_image_additional"]
        .into_iter()
        .filter_map(|field| {
            body.get(field)
                .and_then(Value::as_str)
                .filter(|url| !url.is_empty())
                .map(str::to_string)
        })
        .collect();
    urls.extend(shot_urls(http, key, rawg_id).into_iter().take(3));
    urls.dedup();
    (!urls.is_empty()).then_some(urls)
}

struct Fetched {
    bytes: Vec<u8>,
    extension: &'static str,
    width: u32,
}

fn fetch_background(http: &reqwest::blocking::Client, url: &str) -> Option<Fetched> {
    let bytes = http.get(url).send().ok()?.bytes().ok()?;
    if bytes.len() < 1024 {
        return None;
    }
    let format = image::guess_format(&bytes).ok()?;
    let extension = match format {
        image::ImageFormat::Jpeg => "jpg",
        image::ImageFormat::Png => "png",
        image::ImageFormat::WebP => "webp",
        _ => return None,
    };
    // No guardar respuestas corruptas como si fueran el fondo del juego.
    let image = image::load_from_memory(&bytes).ok()?;
    Some(Fetched {
        bytes: bytes.to_vec(),
        extension,
        width: image.width(),
    })
}

fn store_background(dir: &Path, image: &Fetched) -> Option<PathBuf> {
    std::fs::create_dir_all(dir).ok()?;
    let path = dir.join(format!("background.{}", image.extension));
    write_atomic(&path, &image.bytes).then_some(path)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> bool {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let Some(folder) = path.parent() else {
        return false;
    };
    if std::fs::create_dir_all(folder).is_err() {
        return false;
    }
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp = folder.join(format!(".background-{unique}.tmp"));
    if std::fs::write(&temp, bytes).is_err() {
        return false;
    }
    if std::fs::rename(&temp, path).is_ok() {
        true
    } else {
        let _ = std::fs::remove_file(&temp);
        false
    }
}

/// Juego de RAWG que corresponde al título: exacto, luego el que empieza igual.
fn find_game(http: &reqwest::blocking::Client, key: &str, title: &str) -> Option<u32> {
    let body: Value = http
        .get(format!("{BASE}/games"))
        .query(&[("key", key), ("search", title), ("page_size", "5")])
        .send()
        .ok()?
        .json()
        .ok()?;
    let results = body.get("results")?.as_array()?;
    let needle = normalize(title);

    let exact = results
        .iter()
        .find(|game| name_key(game).as_deref() == Some(needle.as_str()));
    let loose = results.iter().find(|game| {
        name_key(game)
            .map(|name| name.len() >= 3 && (needle.starts_with(&name) || name.starts_with(&needle)))
            .unwrap_or(false)
    });
    exact
        .or(loose)
        .or_else(|| results.first())?
        .get("id")?
        .as_u64()
        .map(|id| id as u32)
}

/// Id de RAWG y capturas: usa el id guardado y recurre a la búsqueda si falla.
fn resolve(
    http: &reqwest::blocking::Client,
    key: &str,
    title: &str,
    known: Option<u32>,
) -> Option<(u32, Vec<String>)> {
    if let Some(id) = known {
        let urls = shot_urls(http, key, id);
        if !urls.is_empty() {
            return Some((id, urls));
        }
    }
    let id = find_game(http, key, title)?;
    let urls = shot_urls(http, key, id);
    (!urls.is_empty()).then_some((id, urls))
}

fn name_key(game: &Value) -> Option<String> {
    game.get("name").and_then(Value::as_str).map(normalize)
}

fn shot_urls(http: &reqwest::blocking::Client, key: &str, rawg_id: u32) -> Vec<String> {
    let body: Value = match http
        .get(format!("{BASE}/games/{rawg_id}/screenshots"))
        .query(&[("key", key), ("page_size", "6")])
        .send()
        .ok()
        .and_then(|response| response.json().ok())
    {
        Some(body) => body,
        None => return Vec::new(),
    };
    body.get("results")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("image").and_then(Value::as_str))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn download(http: &reqwest::blocking::Client, url: &str, target: &Path) -> bool {
    let Some(parent) = target.parent() else {
        return false;
    };
    let Ok(response) = http.get(url).send() else {
        return false;
    };
    let Ok(bytes) = response.bytes() else {
        return false;
    };
    // Evita guardar páginas de error como si fueran capturas.
    if bytes.len() < 1024 || !bytes.starts_with(&[0xFF, 0xD8]) {
        return false;
    }
    std::fs::create_dir_all(parent).is_ok() && std::fs::write(target, &bytes).is_ok()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn elige_el_juego_que_empieza_igual() {
        let results = vec![
            json!({ "id": 1, "name": "Need for Speed Rivals" }),
            json!({ "id": 2, "name": "Need for Speed: Underground 2" }),
        ];
        let needle = super::normalize("Need For Speed Underground 2 Opti");
        let loose = results.iter().find(|game| {
            super::name_key(game)
                .map(|name| needle.starts_with(&name))
                .unwrap_or(false)
        });
        assert_eq!(loose.and_then(|game| game["id"].as_u64()), Some(2));
    }
}
