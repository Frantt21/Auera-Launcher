use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

const BASE: &str = "https://www.steamgriddb.com/api/v2";

pub struct Client {
    http: reqwest::blocking::Client,
    key: String,
}

pub struct AssetUrls {
    pub hero: Option<String>,
    pub cover: Option<String>,
    pub logo: Option<String>,
    pub icon: Option<String>,
}

/// Los huecos de arte que guarda la biblioteca.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Slot {
    Hero,
    Cover,
    Logo,
    Icon,
    /// Fondo de la ficha. Se descarga de RAWG, no de SteamGridDB.
    Background,
}

impl Slot {
    pub const ALL: [Slot; 4] = [Slot::Hero, Slot::Cover, Slot::Logo, Slot::Icon];
    pub const PICKER: [Slot; 5] = [Slot::Hero, Slot::Cover, Slot::Logo, Slot::Icon, Slot::Background];

    pub fn key(self) -> &'static str {
        match self {
            Self::Hero => "hero",
            Self::Cover => "cover",
            Self::Logo => "logo",
            Self::Icon => "icon",
            Self::Background => "background",
        }
    }

    pub fn from_key(value: &str) -> Option<Self> {
        Self::PICKER.into_iter().find(|slot| slot.key() == value)
    }

    /// Filtros de la API para que cada hueco reciba lo que le corresponde:
    /// paneles de 600x900 o 512x512 y logos/iconos en png o webp.
    fn path(self, game_id: u32) -> String {
        match self {
            Self::Hero => format!("heroes/game/{game_id}?types=static"),
            Self::Cover => {
                format!("grids/game/{game_id}?dimensions=600x900,512x512&types=static")
            }
            Self::Logo => format!("logos/game/{game_id}?mimes=image/png,image/webp"),
            Self::Icon => format!("icons/game/{game_id}?mimes=image/png"),
            Self::Background => String::new(),
        }
    }
}

/// Una imagen concreta de SteamGridDB, con su miniatura para el selector.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Asset {
    pub slot: Slot,
    /// Origen de la imagen: "SteamGridDB" o "Steam".
    pub source: &'static str,
    pub url: String,
    pub thumb: String,
    pub width: u32,
    pub height: u32,
}

/// Hueco de `Art` al que corresponde cada tipo.
pub fn slot_mut(art: &mut crate::model::Art, slot: Slot) -> &mut Option<PathBuf> {
    match slot {
        Slot::Hero => &mut art.hero,
        Slot::Cover => &mut art.cover,
        Slot::Logo => &mut art.logo,
        Slot::Icon => &mut art.icon,
        Slot::Background => &mut art.background,
    }
}

/// URL de origen del hueco indicado.
pub fn url_slot_mut(art: &mut crate::model::ArtUrls, slot: Slot) -> &mut Option<String> {
    match slot {
        Slot::Hero => &mut art.hero,
        Slot::Cover => &mut art.cover,
        Slot::Logo => &mut art.logo,
        Slot::Icon => &mut art.icon,
        Slot::Background => &mut art.background,
    }
}

fn url_slot(art: &crate::model::ArtUrls, slot: Slot) -> Option<&String> {
    match slot {
        Slot::Hero => art.hero.as_ref(),
        Slot::Cover => art.cover.as_ref(),
        Slot::Logo => art.logo.as_ref(),
        Slot::Icon => art.icon.as_ref(),
        Slot::Background => art.background.as_ref(),
    }
}

impl Client {
    pub fn new(key: &str) -> Option<Self> {
        Some(Self {
            http: super::client()?,
            key: key.trim().to_string(),
        })
    }

    fn get(&self, path: &str) -> Option<Value> {
        let response = self
            .http
            .get(format!("{BASE}/{path}"))
            .bearer_auth(&self.key)
            .send()
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        response.json().ok()
    }

    /// Coincidencia directa por appid de Steam (mucho más fiable que el nombre).
    pub fn game_by_steam(&self, app_id: u32) -> Option<u32> {
        let body = self.get(&format!("games/steam/{app_id}"))?;
        body.get("data")?.get("id")?.as_u64().map(|id| id as u32)
    }

    /// Autocompletado por nombre; devuelve (id, nombre).
    pub fn search_games(&self, term: &str) -> Vec<(u32, String)> {
        let encoded: String = urlencode(term);
        let Some(body) = self.get(&format!("search/autocomplete/{encoded}")) else {
            return Vec::new();
        };
        body.get("data")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let id = item.get("id")?.as_u64()? as u32;
                        let name = item.get("name")?.as_str()?.to_string();
                        Some((id, name))
                    })
                    .take(8)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Primera URL disponible por tipo de recurso para un id de SteamGridDB.
    pub fn assets(&self, game_id: u32) -> AssetUrls {
        AssetUrls {
            hero: self.first_url(&format!("heroes/game/{game_id}")),
            cover: self.first_url(&format!(
                "grids/game/{game_id}?dimensions=600x900&types=static"
            )),
            logo: self.first_url(&format!("logos/game/{game_id}")),
            // Los iconos por defecto son .ico y el decoder no los soporta.
            icon: self.first_url(&format!("icons/game/{game_id}?mimes=image/png")),
        }
    }

    /// Imágenes disponibles de un tipo; la miniatura evita descargar la grande
    /// solo para verla en el selector.
    pub fn list(&self, slot: Slot, game_id: u32) -> Vec<Asset> {
        const LIMIT: usize = 32;
        let Some(body) = self.get(&slot.path(game_id)) else {
            return Vec::new();
        };
        body.get("data")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let url = item.get("url")?.as_str()?.to_string();
                        let thumb = item
                            .get("thumb")
                            .and_then(Value::as_str)
                            .filter(|thumb| !thumb.is_empty())
                            .unwrap_or(&url)
                            .to_string();
                        Some(Asset {
                            slot,
                            source: "SteamGridDB",
                            thumb,
                            url,
                            width: item.get("width").and_then(Value::as_u64).unwrap_or(0) as u32,
                            height: item.get("height").and_then(Value::as_u64).unwrap_or(0) as u32,
                        })
                    })
                    .take(LIMIT)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn first_url(&self, path: &str) -> Option<String> {
        let body = self.get(path)?;
        body.get("data")?.as_array()?.iter().find_map(|asset| {
            asset
                .get("url")?
                .as_str()
                .filter(|url| !url.is_empty())
                .map(str::to_string)
        })
    }

    pub fn download(&self, url: &str, target: &Path) -> Option<()> {
        let bytes = self.http.get(url).send().ok()?.bytes().ok()?;
        std::fs::create_dir_all(target.parent()?).ok()?;
        std::fs::write(target, &bytes).ok()
    }

    pub fn http(&self) -> &reqwest::blocking::Client {
        &self.http
    }
}

pub fn cache_dir(game_id: &str) -> PathBuf {
    crate::config::art_dir().join(sanitize(game_id))
}

/// Nombre estable por URL: al cambiar de imagen cambia la ruta y con ella la
/// miniatura y el acento guardados en caché.
pub fn asset_file(slot: Slot, url: &str) -> String {
    // Las capturas de Steam llevan `?t=...`; sin quitar la query la extensión
    // se pierde y un JPEG acaba guardado como `.png`, que el decodificador no
    // puede abrir por extensión.
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let extension = path
        .rsplit('.')
        .next()
        .filter(|ext| ext.len() <= 4 && ext.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or("png")
        .to_lowercase();
    format!("{}-{:08x}.{}", slot.key(), hash(url), extension)
}

/// Nombre para una imagen elegida a mano. Depende del archivo, así que volver
/// a elegirlo tras editarlo cambia la ruta y refresca la caché.
pub fn manual_file(slot: Slot, source: &Path) -> String {
    let extension = source
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_lowercase)
        .filter(|ext| matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp"))
        .unwrap_or_else(|| "png".to_string());
    let meta = std::fs::metadata(source).ok();
    let size = meta.as_ref().map(|meta| meta.len()).unwrap_or(0);
    let modified = meta
        .and_then(|meta| meta.modified().ok())
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|since| since.as_millis())
        .unwrap_or(0);
    let key = format!("{}|{size}|{modified}", source.display());
    format!("{}-manual-{:08x}.{}", slot.key(), hash(&key), extension)
}

fn hash(value: &str) -> u32 {
    value
        .bytes()
        .fold(2166136261, |acc, byte| (acc ^ byte as u32).wrapping_mul(16777619))
}

fn sanitize(value: &str) -> String {
    value
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

fn urlencode(value: &str) -> String {
    value
        .chars()
        .flat_map(|c| match c {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '-' | '_' | '.' | '~' => vec![c],
            ' ' => vec!['%', '2', '0'],
            other => format!("%{:02X}", other as u32).chars().collect(),
        })
        .collect()
}

fn download_to(
    http: &reqwest::blocking::Client,
    url: &str,
    target: &Path,
    force: bool,
) -> bool {
    if target.is_file() && !force {
        return true;
    }
    let Ok(response) = http.get(url).send() else {
        return false;
    };
    if !response.status().is_success() {
        return false;
    }
    let Ok(bytes) = response.bytes() else {
        return false;
    };
    if bytes.is_empty() {
        return false;
    }
    let Some(parent) = target.parent() else {
        return false;
    };
    std::fs::create_dir_all(parent).is_ok() && std::fs::write(target, &bytes).is_ok()
}

/// Vuelve a descargar el arte que falte usando las URLs guardadas en el
/// juego. No consulta las APIs y sirve para restaurar la caché local desde
/// la nube o tras borrar las carpetas de arte.
pub fn restore_from_urls(
    http: &reqwest::blocking::Client,
    game_id: &str,
    art: &mut crate::model::Art,
) -> bool {
    let dir = cache_dir(game_id);
    let mut changed = false;
    for slot in Slot::PICKER {
        let has_file = slot_mut(art, slot)
            .as_ref()
            .map(|path| path.is_file())
            .unwrap_or(false);
        if has_file {
            continue;
        }
        let Some(url) = url_slot(&art.urls, slot).cloned() else {
            continue;
        };
        let target = dir.join(asset_file(slot, &url));
        let ok = if slot == Slot::Background {
            super::rawg::download_background_to(&url, &target)
        } else {
            download_to(http, &url, &target, false)
        };
        if ok && target.is_file() {
            *slot_mut(art, slot) = Some(target);
            changed = true;
        }
    }
    changed
}

/// Descarga el arte que falte para un juego y devuelve las rutas locales
/// junto al id de SteamGridDB resuelto (para no repetir la búsqueda).
pub fn fetch_assets(
    client: &Client,
    game_id: &str,
    game: &crate::model::Game,
    force: bool,
) -> (crate::model::Art, Option<u32>) {
    let mut art = game.art.clone();
    let http = client.http();
    if !force {
        restore_from_urls(http, game_id, &mut art);
        if !art.needs_download() {
            return (art, game.sgdb_id);
        }
    }

    let sgdb_id = match game.sgdb_id {
        Some(id) => Some(id),
        None => game
            .app_id
            .and_then(|app_id| client.game_by_steam(app_id))
            .or_else(|| {
                client
                    .search_games(&game.title)
                    .into_iter()
                    .next()
                    .map(|(id, _)| id)
            }),
    };
    let Some(sgdb_id) = sgdb_id else {
        return (art, None);
    };
    // Límite público de la API: 2 peticiones por segundo.
    std::thread::sleep(Duration::from_millis(350));

    let AssetUrls {
        hero,
        cover,
        logo,
        icon,
    } = client.assets(sgdb_id);
    let dir = cache_dir(game_id);
    let mut store = |slot: Slot, url: Option<String>| -> bool {
        let current = slot_mut(&mut art, slot)
            .as_ref()
            .map(|path| path.is_file())
            .unwrap_or(false);
        if !force && current {
            return true;
        }
        let Some(url) = url else {
            return current;
        };
        let target = dir.join(asset_file(slot, &url));
        if download_to(http, &url, &target, force) {
            *slot_mut(&mut art, slot) = Some(target);
            *url_slot_mut(&mut art.urls, slot) = Some(url);
            true
        } else {
            current
        }
    };

    // El hero 2x de Steam tiene más resolución que el de SteamGridDB; solo se
    // recurre a SteamGridDB cuando esa app no lo publica.
    let steam_hero = game
        .app_id
        .map(|app_id| store(Slot::Hero, Some(super::steamart::large_hero(app_id))))
        .unwrap_or(false);
    if !steam_hero {
        store(Slot::Hero, hero);
    }
    store(Slot::Cover, cover);
    store(Slot::Logo, logo);
    store(Slot::Icon, icon);
    drop(store);
    (art, Some(sgdb_id))
}


#[cfg(test)]
mod tests {
    #[test]
    fn nombra_la_imagen_elegida_a_mano() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/art-test");
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("panel.png");
        image::RgbImage::from_pixel(4, 4, image::Rgb([9, 9, 9]))
            .save(&source)
            .unwrap();
        let name = super::manual_file(super::Slot::Cover, &source);
        assert!(name.starts_with("cover-manual-"));
        assert!(name.ends_with(".png"));
        assert_eq!(name, super::manual_file(super::Slot::Cover, &source));
        assert_ne!(name, super::manual_file(super::Slot::Hero, &source));
    }

    #[test]
    fn conserva_la_extension_aunque_la_url_tenga_query() {
        let url = "https://cdn.example/ss_juego.1920x1080.jpg?t=1795011072";
        let name = super::asset_file(super::Slot::Hero, url);
        assert!(name.ends_with(".jpg"));
        assert_ne!(name, super::asset_file(super::Slot::Cover, url));
    }
}
