//! Non-secret versioned application configuration persistence and OS keychain secrets.
//!
//! Migrates Milestone 1.5 single-model `config.json` to version 2 (per-provider
//! saved-models lists, routing mode/rules/fallback chain, sidebar & last
//! conversation state, and history character budget). API keys are never stored here.

pub mod secrets;

use crate::providers::ApiFormat;
use crate::router::RoutingConfig;
use crate::store::history::DEFAULT_HISTORY_CHAR_BUDGET;
use directories::{BaseDirs, ProjectDirs};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const CURRENT_CONFIG_VERSION: u32 = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedModel {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ModelRef {
    pub provider: ApiFormat,
    pub model_id: String,
}

impl ModelRef {
    pub fn display_label(&self) -> String {
        format!("{} · {}", self.provider.slug(), self.model_id)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderConfig {
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub models: Vec<SavedModel>,
}

fn default_history_char_limit() -> usize {
    DEFAULT_HISTORY_CHAR_BUDGET
}

/// Non-secret user settings persisted at `config_dir()/Anu/config.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppConfig {
    pub version: u32,
    #[serde(default)]
    pub active_provider: Option<ApiFormat>,
    #[serde(default)]
    pub active_model_id: Option<String>,
    #[serde(default)]
    pub last_conversation_id: Option<String>,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    #[serde(default = "default_history_char_limit")]
    pub history_char_limit: usize,
    #[serde(default)]
    pub providers: BTreeMap<ApiFormat, ProviderConfig>,
    #[serde(default)]
    pub routing: RoutingConfig,
    #[serde(default)]
    pub update_repo: Option<String>,
    #[serde(default)]
    pub check_updates_on_startup: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: CURRENT_CONFIG_VERSION,
            active_provider: None,
            active_model_id: None,
            last_conversation_id: None,
            sidebar_collapsed: false,
            history_char_limit: DEFAULT_HISTORY_CHAR_BUDGET,
            providers: BTreeMap::new(),
            routing: RoutingConfig::default(),
            update_repo: None,
            check_updates_on_startup: false,
        }
    }
}

impl AppConfig {
    pub fn provider_config(&self, format: ApiFormat) -> ProviderConfig {
        self.providers.get(&format).cloned().unwrap_or_default()
    }

    pub fn provider_config_mut(&mut self, format: ApiFormat) -> &mut ProviderConfig {
        self.providers.entry(format).or_default()
    }

    pub fn active_model_ref(&self) -> Option<ModelRef> {
        let provider = self.active_provider?;
        let model_id = self.active_model_id.as_deref()?.trim();
        if model_id.is_empty() {
            return None;
        }
        Some(ModelRef {
            provider,
            model_id: model_id.to_owned(),
        })
    }

    pub fn all_saved_models(&self) -> Vec<ModelRef> {
        let mut out = Vec::new();
        for (&provider, cfg) in &self.providers {
            for model in &cfg.models {
                if !model.id.trim().is_empty() {
                    out.push(ModelRef {
                        provider,
                        model_id: model.id.clone(),
                    });
                }
            }
        }
        out
    }

    pub fn add_model(&mut self, format: ApiFormat, id: String, label: String) -> bool {
        let clean_id = id.trim().to_owned();
        if clean_id.is_empty() {
            return false;
        }
        let clean_label = if label.trim().is_empty() {
            clean_id.clone()
        } else {
            label.trim().to_owned()
        };

        let entry = self.provider_config_mut(format);
        if entry.models.iter().any(|m| m.id == clean_id) {
            return false;
        }
        entry.models.push(SavedModel {
            id: clean_id.clone(),
            label: clean_label,
        });
        if self.active_provider.is_none() || self.active_model_id.is_none() {
            self.active_provider = Some(format);
            self.active_model_id = Some(clean_id);
        }
        true
    }

    pub fn remove_model(&mut self, format: ApiFormat, model_id: &str) {
        if let Some(entry) = self.providers.get_mut(&format) {
            entry.models.retain(|m| m.id != model_id);
        }
        if self.active_provider == Some(format) && self.active_model_id.as_deref() == Some(model_id)
        {
            self.active_model_id = self
                .providers
                .get(&format)
                .and_then(|p| p.models.first())
                .map(|m| m.id.clone());
        }
    }
}

#[derive(Debug, Deserialize)]
struct LegacyConfigV1 {
    #[serde(default)]
    provider_format: Option<ApiFormat>,
    #[serde(default)]
    base_url: String,
    #[serde(default)]
    model_id: String,
}

/// Parses either a v2 `AppConfig` or migrates a v1.5 single-model config JSON.
/// Returns `AppConfig::default()` on empty or corrupt input without panicking.
pub fn parse_config_str(raw: &str) -> AppConfig {
    if raw.trim().is_empty() {
        return AppConfig::default();
    }

    let value: serde_json::Value = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(err) => {
            tracing::warn!("Corrupt config JSON ({err}); using empty defaults");
            return AppConfig::default();
        }
    };

    let version = value.get("version").and_then(|v| v.as_u64());
    match version {
        Some(v) if v == u64::from(CURRENT_CONFIG_VERSION) => {
            match serde_json::from_value::<AppConfig>(value) {
                Ok(mut cfg) => {
                    cfg.version = CURRENT_CONFIG_VERSION;
                    if cfg.history_char_limit == 0 {
                        cfg.history_char_limit = DEFAULT_HISTORY_CHAR_BUDGET;
                    }
                    cfg
                }
                Err(err) => {
                    tracing::warn!("Corrupt v2 config ({err}); using empty defaults");
                    AppConfig::default()
                }
            }
        }
        None | Some(1) => match serde_json::from_value::<LegacyConfigV1>(value) {
            Ok(legacy) => migrate_v1(legacy),
            Err(err) => {
                tracing::warn!("Corrupt legacy v1 config ({err}); using empty defaults");
                AppConfig::default()
            }
        },
        Some(other) => {
            tracing::warn!("Unknown config version {other}; using empty defaults");
            AppConfig::default()
        }
    }
}

fn migrate_v1(legacy: LegacyConfigV1) -> AppConfig {
    let mut cfg = AppConfig::default();
    if let Some(format) = legacy.provider_format {
        let model_trimmed = legacy.model_id.trim();
        let mut models = Vec::new();
        if !model_trimmed.is_empty() {
            models.push(SavedModel {
                id: model_trimmed.to_owned(),
                label: model_trimmed.to_owned(),
            });
            cfg.active_model_id = Some(model_trimmed.to_owned());
        }
        cfg.active_provider = Some(format);
        cfg.providers.insert(
            format,
            ProviderConfig {
                base_url: legacy.base_url,
                models,
            },
        );
    }
    cfg
}

/// Returns the per-user Anu data directory (e.g. `%APPDATA%\Anu\`).
pub fn app_data_dir() -> Option<PathBuf> {
    ProjectDirs::from("com", "anu", "Anu").map(|dirs| dirs.data_dir().to_path_buf())
}

/// Returns `config_dir()/Anu/config.json`.
pub fn config_file_path() -> Option<PathBuf> {
    BaseDirs::new().map(|dirs| dirs.config_dir().join("Anu").join("config.json"))
}

/// Loads `AppConfig` from `path`. Missing, unreadable, or corrupt JSON files
/// fall back cleanly to empty defaults without panicking.
pub fn load_config_from(path: &Path) -> AppConfig {
    let raw = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(err) => {
            if err.kind() != io::ErrorKind::NotFound {
                tracing::warn!("Failed to read config at {}: {err}", path.display());
            }
            return AppConfig::default();
        }
    };
    parse_config_str(&raw)
}

/// Saves `AppConfig` as JSON to `path`, creating parent directories as needed.
pub fn save_config_to(path: &Path, config: &AppConfig) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(config)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    fs::write(path, json)
}

/// Loads `AppConfig` from the standard user config path.
pub fn load_config() -> AppConfig {
    match config_file_path() {
        Some(path) => load_config_from(&path),
        None => AppConfig::default(),
    }
}

/// Saves `AppConfig` to the standard user config path.
pub fn save_config(config: &AppConfig) -> io::Result<()> {
    let Some(path) = config_file_path() else {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "could not determine OS config directory",
        ));
    };
    save_config_to(&path, config)
}

#[cfg(test)]
mod tests {
    use super::{
        AppConfig, CURRENT_CONFIG_VERSION, ModelRef, ProviderConfig, SavedModel, load_config_from,
        parse_config_str, save_config_to,
    };
    use crate::providers::ApiFormat;
    use crate::router::{RoutingConfig, RoutingMode, RoutingRule, RuleCondition};
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_config_path(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock")
            .as_nanos();
        std::env::temp_dir()
            .join(format!("anu-core-test-{tag}-{}-{nanos}", std::process::id()))
            .join("Anu")
            .join("config.json")
    }

    #[test]
    fn migrates_v1_5_single_model_config_to_v2() {
        let v1 = r#"{
            "provider_format": "openai-compatible",
            "base_url": "https://openrouter.ai/api/v1",
            "model_id": "meta-llama/llama-3.3-70b-instruct"
        }"#;
        let cfg = parse_config_str(v1);
        assert_eq!(cfg.version, CURRENT_CONFIG_VERSION);
        assert_eq!(cfg.active_provider, Some(ApiFormat::OpenAiCompatible));
        assert_eq!(
            cfg.active_model_id.as_deref(),
            Some("meta-llama/llama-3.3-70b-instruct")
        );
        let p = cfg.provider_config(ApiFormat::OpenAiCompatible);
        assert_eq!(p.base_url, "https://openrouter.ai/api/v1");
        assert_eq!(
            p.models,
            vec![SavedModel {
                id: String::from("meta-llama/llama-3.3-70b-instruct"),
                label: String::from("meta-llama/llama-3.3-70b-instruct"),
            }]
        );
    }

    #[test]
    fn config_roundtrip_v2() {
        let path = temp_config_path("roundtrip-v2");
        let mut cfg = AppConfig {
            version: CURRENT_CONFIG_VERSION,
            active_provider: Some(ApiFormat::Gemini),
            active_model_id: Some(String::from("gemini-2.5-flash")),
            last_conversation_id: Some(String::from("conv_123")),
            sidebar_collapsed: true,
            history_char_limit: 16_000,
            providers: Default::default(),
            routing: RoutingConfig {
                mode: RoutingMode::Rules,
                rules: vec![RoutingRule {
                    condition: RuleCondition::PromptContainsCodeFence,
                    target: ModelRef {
                        provider: ApiFormat::Anthropic,
                        model_id: String::from("claude-sonnet-4-20250514"),
                    },
                }],
                fallback_chain: vec![ModelRef {
                    provider: ApiFormat::Gemini,
                    model_id: String::from("gemini-2.5-flash"),
                }],
            },
            update_repo: Some(String::from("octocat/anu")),
            check_updates_on_startup: true,
        };
        cfg.providers.insert(
            ApiFormat::Gemini,
            ProviderConfig {
                base_url: String::from("https://generativelanguage.googleapis.com/v1beta"),
                models: vec![SavedModel {
                    id: String::from("gemini-2.5-flash"),
                    label: String::from("Gemini Flash"),
                }],
            },
        );

        save_config_to(&path, &cfg).expect("save config");
        let loaded = load_config_from(&path);
        assert_eq!(loaded, cfg);

        let _ = fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn missing_file_returns_empty_defaults() {
        let path = temp_config_path("missing");
        assert!(!path.exists());
        let loaded = load_config_from(&path);
        assert_eq!(loaded, AppConfig::default());
        assert_eq!(loaded.active_provider, None);
        assert_eq!(loaded.active_model_id, None);
        assert!(loaded.providers.is_empty());
    }

    #[test]
    fn corrupt_file_returns_empty_defaults() {
        let path = temp_config_path("corrupt");
        fs::create_dir_all(path.parent().unwrap()).expect("create temp dir");
        fs::write(&path, "{not valid json!!! [").expect("write corrupt config");

        let loaded = load_config_from(&path);
        assert_eq!(loaded, AppConfig::default());

        let _ = fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn serialized_config_contains_no_key_material() {
        let mut cfg = AppConfig::default();
        cfg.active_provider = Some(ApiFormat::OpenAiCompatible);
        cfg.provider_config_mut(ApiFormat::OpenAiCompatible).base_url =
            String::from("https://api.example.com/v1");
        cfg.add_model(
            ApiFormat::OpenAiCompatible,
            String::from("example-model"),
            String::from("Example"),
        );

        let json = serde_json::to_string_pretty(&cfg).expect("serialize config");
        let lower = json.to_lowercase();
        assert!(!lower.contains("api_key"));
        assert!(!lower.contains("apikey"));
        assert!(!lower.contains("secret"));
        assert!(!lower.contains("password"));
        assert!(!lower.contains("token"));
    }
}
