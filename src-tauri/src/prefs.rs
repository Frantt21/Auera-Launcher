use serde::{Deserialize, Serialize};

use crate::db::Database;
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
    /// Marca de la última modificación local; decide qué filtros/orden ganan.
    #[serde(default)]
    pub sync_updated_at: i64,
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
            sync_updated_at: 0,
        }
    }
}

impl Prefs {
    pub fn load(db: &Database) -> Self {
        db.load_prefs().unwrap_or_else(|error| {
            eprintln!("No se pudieron cargar las preferencias: {error}");
            Self::default()
        })
    }

    pub fn save(&self, db: &Database) {
        if let Err(error) = db.save_prefs(self) {
            eprintln!("No se pudieron guardar las preferencias: {error}");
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
