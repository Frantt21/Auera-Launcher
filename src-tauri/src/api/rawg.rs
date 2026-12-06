use std::path::{Path, PathBuf};

use serde_json::Value;

use super::client;
use crate::scan::normalize;

const BASE: &str = "https://api.rawg.io/api";
/// Capturas por juego: bastan para el carrusel y son ligeras de descargar.
const LIMIT: usize = 6;
/// Marca un juego sin capturas para no repetir la consulta en cada visita.
const EMPTY: &str = ".none";

pub fn cache_dir(game_id: &str) -> PathBuf {
    let slug: String = game_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    crate::config::data_dir().join("shots").join(slug)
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
