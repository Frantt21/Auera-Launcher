use std::time::Duration;

use serde_json::Value;

use super::steamgrid::Asset;

const CDN: &str = "https://cdn.cloudflare.steamstatic.com/steam/apps";
const STORE: &str = "https://store.steampowered.com/api";

/// App de Steam que corresponde a un título, para juegos de otras tiendas.
pub fn app_id_by_title(title: &str) -> Option<u32> {
    store_items(title)?
        .first()?
        .get("id")?
        .as_u64()
        .map(|id| id as u32)
}

/// Igual que `app_id_by_title`, pero exige coincidencia exacta normalizada del
/// nombre para no asignar un app_id de Steam a juegos locales sin relación.
pub fn exact_app_id_by_title(title: &str) -> Option<u32> {
    let needle = crate::scan::normalize(title);
    if needle.is_empty() {
        return None;
    }
    store_items(title)?
        .iter()
        .find(|item| {
            item.get("name")
                .and_then(Value::as_str)
                .map(|name| crate::scan::normalize(name) == needle)
                .unwrap_or(false)
        })?
        .get("id")?
        .as_u64()
        .map(|id| id as u32)
}

fn store_items(title: &str) -> Option<Vec<Value>> {
    let client = super::client()?;
    let body: Value = client
        .get(format!("{STORE}/storesearch/"))
        .query(&[("term", title), ("cc", "us"), ("l", "en")])
        .timeout(Duration::from_secs(10))
        .send()
        .ok()?
        .json()
        .ok()?;
    body.get("items")?.as_array().cloned()
}

/// Banner grande del CDN; no todas las apps lo tienen.
pub fn large_hero(app_id: u32) -> String {
    format!("{CDN}/{app_id}/library_hero_2x.jpg")
}

/// Banners disponibles: el 2x es 3840x1240 y las capturas 1920x1080, ambas
/// bastante mejores que los heroes de SteamGridDB (1920x620).
pub fn banners(app_id: u32) -> Vec<Asset> {
    let Some(client) = super::client() else {
        return Vec::new();
    };
    let hero = format!("{CDN}/{app_id}/library_hero.jpg");
    let wide = large_hero(app_id);
    let mut out = Vec::new();
    // La miniatura del 2x es el 1x: así el selector no descarga 1,3 MB por imagen.
    if exists(&client, &wide) {
        out.push(banner(wide, hero.clone(), 3840, 1240));
    }
    if exists(&client, &hero) {
        out.push(banner(hero.clone(), hero, 1920, 620));
    }
    for (url, thumb) in screenshots(&client, app_id) {
        out.push(banner(url, thumb, 1920, 1080));
    }
    out
}

fn banner(url: String, thumb: String, width: u32, height: u32) -> Asset {
    Asset {
        slot: super::steamgrid::Slot::Hero,
        url,
        thumb,
        width,
        height,
        source: "Steam",
    }
}

fn exists(client: &reqwest::blocking::Client, url: &str) -> bool {
    client
        .head(url)
        .timeout(Duration::from_secs(8))
        .send()
        .map(|response| response.status().is_success())
        .unwrap_or(false)
}

fn screenshots(client: &reqwest::blocking::Client, app_id: u32) -> Vec<(String, String)> {
    const LIMIT: usize = 8;
    let Ok(response) = client
        .get(format!("{STORE}/appdetails"))
        .query(&[
            ("appids", app_id.to_string()),
            ("filters", "screenshots".to_string()),
            ("l", "spanish".to_string()),
        ])
        .timeout(Duration::from_secs(12))
        .send()
    else {
        return Vec::new();
    };
    let Ok(body) = response.json::<Value>() else {
        return Vec::new();
    };
    body.get(app_id.to_string())
        .and_then(|app| app.get("data"))
        .and_then(|data| data.get("screenshots"))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let url = item.get("path_full")?.as_str()?.to_string();
                    let thumb = item
                        .get("path_thumbnail")
                        .and_then(Value::as_str)
                        .filter(|thumb| !thumb.is_empty())
                        .unwrap_or(&url)
                        .to_string();
                    Some((url, thumb))
                })
                .take(LIMIT)
                .collect()
        })
        .unwrap_or_default()
}

