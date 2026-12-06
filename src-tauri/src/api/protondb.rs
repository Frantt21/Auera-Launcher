use std::collections::HashMap;

use serde_json::Value;

use crate::config;
use crate::model::Tier;

const SUMMARY_URL: &str = "https://www.protondb.com/api/v1/reports/summaries";

type Cache = HashMap<u32, Tier>;

fn cache_path() -> std::path::PathBuf {
    config::data_dir().join("protondb.json")
}

pub fn load_cache() -> Cache {
    std::fs::read_to_string(cache_path())
        .ok()
        .and_then(|raw| serde_json::from_str::<HashMap<String, String>>(&raw).ok())
        .map(|map| {
            map.into_iter()
                .filter_map(|(key, tier)| Some((key.parse().ok()?, Tier::parse(&tier))))
                .collect()
        })
        .unwrap_or_default()
}

pub fn save_cache(cache: &Cache) {
    let serializable: HashMap<String, &str> = cache
        .iter()
        .filter(|(_, tier)| **tier != Tier::Unknown)
        .map(|(id, tier)| (id.to_string(), tier.label()))
        .collect();
    let _ = std::fs::create_dir_all(config::data_dir());
    if let Ok(raw) = serde_json::to_string(&serializable) {
        let _ = std::fs::write(cache_path(), raw);
    }
}

/// Devuelve el tier de un appid de Steam consultando la API pública.
pub fn fetch(app_id: u32) -> Option<Tier> {
    let response = super::client()?
        .get(format!("{SUMMARY_URL}/{app_id}.json"))
        .header("Referer", "https://www.protondb.com/")
        .send()
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let body: Value = response.json().ok()?;
    parse_summary(&body)
}

fn parse_summary(body: &Value) -> Option<Tier> {
    ["trendingTier", "tier", "provisionalTier", "bestReportedTier"]
        .into_iter()
        .filter_map(|key| body.get(key).and_then(Value::as_str))
        .map(Tier::parse)
        .find(|tier| *tier != Tier::Unknown)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_summary_skips_pending_trending_tier() {
        let body = json!({
            "trendingTier": "pending",
            "tier": "gold",
            "bestReportedTier": "platinum"
        });
        assert_eq!(parse_summary(&body), Some(Tier::Gold));
    }

    #[test]
    fn parse_summary_prefers_valid_trending_tier() {
        let body = json!({
            "trendingTier": "platinum",
            "tier": "gold"
        });
        assert_eq!(parse_summary(&body), Some(Tier::Platinum));
    }

    #[test]
    fn parse_summary_returns_none_when_all_unknown() {
        let body = json!({
            "trendingTier": "pending",
            "tier": "pending"
        });
        assert_eq!(parse_summary(&body), None);
    }
}
