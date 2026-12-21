//! Persistent GUI preferences stored in `settings.json` next to the executable.

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GuiSettings {
    pub dark_theme: bool,
    pub auto_stabilize: bool,
    pub auto_record: bool,
    pub auto_record_delay_secs: u64,
    pub minimize_to_tray: bool,
    pub last_profile: Option<String>,
    pub custom_game_dir: String,
    pub record_duration_mins: u64,
}

impl Default for GuiSettings {
    fn default() -> Self {
        Self {
            dark_theme: true,
            auto_stabilize: false,
            auto_record: false,
            auto_record_delay_secs: 45,
            minimize_to_tray: false,
            last_profile: None,
            custom_game_dir: String::new(),
            record_duration_mins: 0,
        }
    }
}

impl GuiSettings {
    pub fn load_or_default(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::GuiSettings;

    #[test]
    fn settings_roundtrip_and_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.json");
        assert_eq!(GuiSettings::load_or_default(&p), GuiSettings::default());

        let s = GuiSettings {
            dark_theme: false,
            auto_stabilize: true,
            auto_record: true,
            auto_record_delay_secs: 30,
            minimize_to_tray: true,
            last_profile: Some("cs2.toml".into()),
            custom_game_dir: r"D:\Games".into(),
            record_duration_mins: 3,
        };
        s.save(&p);
        assert_eq!(GuiSettings::load_or_default(&p), s);

        std::fs::write(&p, "{corrupt json").unwrap();
        assert_eq!(GuiSettings::load_or_default(&p), GuiSettings::default());
    }
}
