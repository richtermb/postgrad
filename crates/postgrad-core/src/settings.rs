//! Settings.
//!
//! The vault location has to live outside the vault, so it is stored in
//! `<config dir>/config.json` ([`AppConfig`]). Everything else lives with the
//! vault in `.postgrad/settings.json` ([`VaultSettings`]). Callers only see
//! the merged [`Settings`].

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::shake::{Sensitivity, ShakeConfig};
use crate::srs::DEFAULT_NEW_CARDS_PER_DAY;
use crate::vault::{atomic_write, default_vault_path, expand_tilde, home_dir, Vault};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentPreference {
    #[default]
    Auto,
    Claude,
    Codex,
}

fn yes() -> bool {
    true
}

fn default_shake_seconds() -> f64 {
    2.0
}

fn default_new_cards() -> u32 {
    DEFAULT_NEW_CARDS_PER_DAY
}

fn default_vault_string() -> String {
    default_vault_path().to_string_lossy().into_owned()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(default = "default_vault_string")]
    pub vault_path: String,
    #[serde(default)]
    pub agent: AgentPreference,
    #[serde(default = "yes")]
    pub agent_web_access: bool,
    #[serde(default = "yes")]
    pub shake_enabled: bool,
    #[serde(default)]
    pub shake_sensitivity: Sensitivity,
    #[serde(default = "default_shake_seconds")]
    pub shake_seconds: f64,
    /// Run the agent automatically after each capture.
    #[serde(default = "yes")]
    pub auto_process: bool,
    #[serde(default = "default_new_cards")]
    pub new_cards_per_day: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self::merge(&AppConfig::default(), VaultSettings::default())
    }
}

impl Settings {
    fn merge(config: &AppConfig, vault: VaultSettings) -> Self {
        Self {
            vault_path: config.vault_path.clone(),
            agent: vault.agent,
            agent_web_access: vault.agent_web_access,
            shake_enabled: vault.shake_enabled,
            shake_sensitivity: vault.shake_sensitivity,
            shake_seconds: vault.shake_seconds,
            auto_process: vault.auto_process,
            new_cards_per_day: vault.new_cards_per_day,
        }
    }

    fn vault_part(&self) -> VaultSettings {
        VaultSettings {
            agent: self.agent,
            agent_web_access: self.agent_web_access,
            shake_enabled: self.shake_enabled,
            shake_sensitivity: self.shake_sensitivity,
            shake_seconds: self.shake_seconds,
            auto_process: self.auto_process,
            new_cards_per_day: self.new_cards_per_day,
        }
    }

    /// Clamps out-of-range values and makes the vault path absolute.
    pub fn normalized(mut self) -> Self {
        self.shake_seconds = if self.shake_seconds.is_finite() {
            self.shake_seconds.clamp(0.5, 10.0)
        } else {
            default_shake_seconds()
        };
        self.new_cards_per_day = self.new_cards_per_day.min(1000);
        let path = if self.vault_path.trim().is_empty() {
            default_vault_path()
        } else {
            expand_tilde(&self.vault_path, home_dir().as_deref())
        };
        let path = if path.is_absolute() {
            path
        } else {
            std::env::current_dir().unwrap_or_default().join(path)
        };
        self.vault_path = path.to_string_lossy().into_owned();
        self
    }

    pub fn vault(&self) -> Vault {
        Vault::new(&self.vault_path)
    }

    pub fn shake_config(&self) -> ShakeConfig {
        ShakeConfig::new(self.shake_sensitivity, self.shake_seconds)
    }

    /// Loads the merged settings. Missing or corrupt files fall back to
    /// defaults rather than failing: the app must always start.
    pub fn load(config_dir: &Path) -> Self {
        let config = AppConfig::load(config_dir);
        let vault = VaultSettings::load(&Vault::new(&config.vault_path));
        Self::merge(&config, vault).normalized()
    }

    /// Saves both halves. Returns the normalized settings that were written.
    pub fn save(self, config_dir: &Path) -> Result<Self> {
        let settings = self.normalized();
        AppConfig {
            vault_path: settings.vault_path.clone(),
        }
        .save(config_dir)?;
        settings.vault_part().save(&settings.vault())?;
        Ok(settings)
    }
}

/// App-level configuration stored outside the vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    #[serde(default = "default_vault_string")]
    pub vault_path: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            vault_path: default_vault_string(),
        }
    }
}

impl AppConfig {
    pub fn path(config_dir: &Path) -> PathBuf {
        config_dir.join("config.json")
    }

    pub fn load(config_dir: &Path) -> Self {
        read_json(&Self::path(config_dir)).unwrap_or_default()
    }

    pub fn save(&self, config_dir: &Path) -> Result<()> {
        atomic_write(&Self::path(config_dir), &serde_json::to_vec_pretty(self)?)
    }
}

/// The settings stored inside the vault, in `.postgrad/settings.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultSettings {
    #[serde(default)]
    pub agent: AgentPreference,
    #[serde(default = "yes")]
    pub agent_web_access: bool,
    #[serde(default = "yes")]
    pub shake_enabled: bool,
    #[serde(default)]
    pub shake_sensitivity: Sensitivity,
    #[serde(default = "default_shake_seconds")]
    pub shake_seconds: f64,
    #[serde(default = "yes")]
    pub auto_process: bool,
    #[serde(default = "default_new_cards")]
    pub new_cards_per_day: u32,
}

impl Default for VaultSettings {
    fn default() -> Self {
        Self {
            agent: AgentPreference::Auto,
            agent_web_access: true,
            shake_enabled: true,
            shake_sensitivity: Sensitivity::Medium,
            shake_seconds: default_shake_seconds(),
            auto_process: true,
            new_cards_per_day: DEFAULT_NEW_CARDS_PER_DAY,
        }
    }
}

impl VaultSettings {
    pub fn load(vault: &Vault) -> Self {
        read_json(&vault.settings_path()).unwrap_or_default()
    }

    pub fn save(&self, vault: &Vault) -> Result<()> {
        atomic_write(&vault.settings_path(), &serde_json::to_vec_pretty(self)?)
    }
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn defaults_match_the_contract() {
        let json = serde_json::to_value(Settings::default()).unwrap();
        assert_eq!(json["agent"], "auto");
        assert_eq!(json["agentWebAccess"], true);
        assert_eq!(json["shakeEnabled"], true);
        assert_eq!(json["shakeSensitivity"], "medium");
        assert_eq!(json["shakeSeconds"], 2.0);
        assert_eq!(json["autoProcess"], true);
        assert_eq!(json["newCardsPerDay"], 20);
        assert!(json["vaultPath"].as_str().unwrap().ends_with("postgrad"));
        assert_eq!(json.as_object().unwrap().len(), 8);
    }

    #[test]
    fn deserializes_partial_and_full_json() {
        let settings: Settings = serde_json::from_value(json!({
            "vaultPath": "/tmp/v", "agent": "codex", "shakeSensitivity": "high", "autoProcess": false
        }))
        .unwrap();
        assert_eq!(settings.agent, AgentPreference::Codex);
        assert_eq!(settings.shake_sensitivity, Sensitivity::High);
        assert!(!settings.auto_process);
        assert!(settings.agent_web_access);
        assert_eq!(settings.new_cards_per_day, 20);
        assert!(serde_json::from_value::<Settings>(json!({"agent": "gpt"})).is_err());
    }

    #[test]
    fn save_splits_and_load_merges() {
        let dir = tempfile::tempdir().unwrap();
        let config_dir = dir.path().join("config");
        let vault_dir = dir.path().join("my vault");
        let settings = Settings {
            vault_path: vault_dir.to_string_lossy().into_owned(),
            agent: AgentPreference::Claude,
            agent_web_access: false,
            shake_seconds: 3.5,
            new_cards_per_day: 7,
            ..Settings::default()
        };
        let saved = settings.clone().save(&config_dir).unwrap();
        assert_eq!(saved, settings);

        let config: serde_json::Value =
            serde_json::from_slice(&fs::read(config_dir.join("config.json")).unwrap()).unwrap();
        assert_eq!(config, json!({ "vaultPath": vault_dir.to_string_lossy() }));
        let in_vault: serde_json::Value =
            serde_json::from_slice(&fs::read(vault_dir.join(".postgrad/settings.json")).unwrap())
                .unwrap();
        assert!(in_vault.get("vaultPath").is_none());
        assert_eq!(in_vault["agent"], "claude");
        assert_eq!(in_vault["newCardsPerDay"], 7);

        assert_eq!(Settings::load(&config_dir), settings);
    }

    #[test]
    fn missing_and_corrupt_files_fall_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = Settings::load(dir.path());
        assert_eq!(loaded, Settings::default().normalized());

        let vault_dir = dir.path().join("v");
        fs::create_dir_all(vault_dir.join(".postgrad")).unwrap();
        fs::write(
            dir.path().join("config.json"),
            json!({"vaultPath": vault_dir}).to_string(),
        )
        .unwrap();
        fs::write(vault_dir.join(".postgrad/settings.json"), "{ not json").unwrap();
        let loaded = Settings::load(dir.path());
        assert_eq!(loaded.vault_path, vault_dir.to_string_lossy());
        assert_eq!(loaded.agent, AgentPreference::Auto);

        // Unknown keys and missing keys are tolerated.
        fs::write(
            vault_dir.join(".postgrad/settings.json"),
            r#"{"agent":"codex","future":1}"#,
        )
        .unwrap();
        let loaded = Settings::load(dir.path());
        assert_eq!(loaded.agent, AgentPreference::Codex);
        assert!(loaded.shake_enabled);
    }

    #[test]
    fn normalization_clamps_values() {
        let settings = Settings {
            vault_path: "  ".into(),
            shake_seconds: f64::NAN,
            new_cards_per_day: 1_000_000,
            ..Settings::default()
        }
        .normalized();
        assert_eq!(settings.shake_seconds, 2.0);
        assert_eq!(settings.new_cards_per_day, 1000);
        assert!(settings.vault_path.ends_with("postgrad"));
        assert!(Path::new(&settings.vault_path).is_absolute());
        let settings = Settings {
            shake_seconds: 0.01,
            ..Settings::default()
        }
        .normalized();
        assert_eq!(settings.shake_seconds, 0.5);
        assert_eq!(settings.shake_config().duration_ms, 500);
    }
}
