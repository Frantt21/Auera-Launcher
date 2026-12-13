use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::config;
use crate::model::{Platform, Source};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    Name,
    #[default]
    Recent,
    Playtime,
    Size,
    Manual,
}

/// Estado de la biblioteca (filtros y orden) que sobrevive al cierre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub sort: Sort,
    pub source: Option<Source>,
    pub platform: Option<Platform>,
    pub favorites_only: bool,
    pub library_order: Vec<String>,
    pub rail_order: Vec<String>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            sort: Sort::Recent,
            source: None,
            platform: None,
            favorites_only: false,
            library_order: Vec::new(),
            rail_order: Vec::new(),
        }
    }
}

impl Prefs {
    fn path() -> PathBuf {
        config::data_dir().join("prefs.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let _ = std::fs::create_dir_all(config::data_dir());
        if let Ok(raw) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(Self::path(), raw);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_orden_manual_se_guarda_en_las_preferencias() {
        let prefs: Prefs = serde_json::from_str(
            r#"{"sort":"manual","library_order":["steam:1","epic:2"],"rail_order":["epic:2"]}"#,
        )
        .unwrap();
        assert_eq!(prefs.sort, Sort::Manual);
        assert_eq!(prefs.library_order, ["steam:1", "epic:2"]);
        assert_eq!(prefs.rail_order, ["epic:2"]);
    }
}
