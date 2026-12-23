//! Per-provider OS keychain & environment secret management via `keyring`.
//!
//! Each provider stores its own credential under target `"anu/<provider>"`
//! (`anu/openai-compatible`, `anu/gemini`, `anu/anthropic`). Full secrets are
//! never kept in UI state, config files, SQLite, logs, or exports.

use crate::providers::ApiFormat;
use keyring::Entry;
use thiserror::Error;

const ENTRY_SERVICE: &str = "anu";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretSource {
    Keychain,
    EnvVar(&'static str),
}

/// Safe metadata exposed to the UI so full API keys never live in UI state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyPresence {
    pub source: SecretSource,
    pub masked: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSecret {
    pub value: String,
    pub source: SecretSource,
}

#[derive(Debug, Error)]
pub enum SecretError {
    #[error("keychain error: {0}")]
    Keyring(#[from] keyring::Error),
}

pub trait SecretBackend {
    fn get_entry(&self, target: &str) -> Result<Option<String>, SecretError>;
    fn set_entry(&mut self, target: &str, secret: &str) -> Result<(), SecretError>;
}

pub struct OsKeyringBackend;

impl OsKeyringBackend {
    fn entry_for(format: ApiFormat) -> Result<Entry, SecretError> {
        let target = KeychainStore::entry_name(format);
        Ok(Entry::new_with_target(&target, ENTRY_SERVICE, format.slug())?)
    }

    fn entry_for_target(target: &str) -> Result<Entry, SecretError> {
        let user = target.strip_prefix("anu/").unwrap_or(target);
        Ok(Entry::new_with_target(target, ENTRY_SERVICE, user)?)
    }
}

impl SecretBackend for OsKeyringBackend {
    fn get_entry(&self, target: &str) -> Result<Option<String>, SecretError> {
        let entry = Self::entry_for_target(target)?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(SecretError::Keyring(err)),
        }
    }

    fn set_entry(&mut self, target: &str, secret: &str) -> Result<(), SecretError> {
        let entry = Self::entry_for_target(target)?;
        if secret.trim().is_empty() {
            let _ = entry.delete_credential();
            return Ok(());
        }
        entry.set_password(secret.trim())?;
        Ok(())
    }
}

pub struct KeychainStore;

impl KeychainStore {
    /// Keychain target entry name: `"anu/<provider>"`.
    pub fn entry_name(format: ApiFormat) -> String {
        format!("anu/{}", format.slug())
    }

    /// Per-provider environment variable fallback (strictly isolated per format).
    pub fn env_var_name(format: ApiFormat) -> &'static str {
        match format {
            ApiFormat::OpenAiCompatible => "OPENAI_API_KEY",
            ApiFormat::Gemini => "GEMINI_API_KEY",
            ApiFormat::Anthropic => "ANTHROPIC_API_KEY",
        }
    }

    pub fn set_provider_key(format: ApiFormat, key: &str) -> Result<(), SecretError> {
        let entry = OsKeyringBackend::entry_for(format)?;
        if key.trim().is_empty() {
            let _ = entry.delete_credential();
            return Ok(());
        }
        entry.set_password(key.trim())?;
        Ok(())
    }

    pub fn get_provider_key(format: ApiFormat) -> Result<Option<String>, SecretError> {
        let entry = OsKeyringBackend::entry_for(format)?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(SecretError::Keyring(err)),
        }
    }

    /// Inspects key availability and returns only masked metadata so the full key
    /// never enters UI state.
    pub fn inspect_provider_key(
        format: ApiFormat,
    ) -> (Option<KeyPresence>, Option<SecretError>) {
        let (resolved, err) = Self::resolve_provider_key(format);
        let presence = resolved.map(|secret| KeyPresence {
            source: secret.source,
            masked: Self::mask_key(&secret.value),
        });
        (presence, err)
    }

    /// Resolves the full API key transiently for a single outbound request, checking
    /// only `format`'s keychain entry `"anu/<provider>"` and then `format`'s own
    /// environment variable. Never falls back to another provider's key.
    pub fn resolve_provider_key(
        format: ApiFormat,
    ) -> (Option<ResolvedSecret>, Option<SecretError>) {
        let backend = OsKeyringBackend;
        Self::resolve_with(format, &backend, |var| std::env::var(var).ok())
    }

    pub fn set_provider_key_with(
        backend: &mut dyn SecretBackend,
        format: ApiFormat,
        key: &str,
    ) -> Result<(), SecretError> {
        let target = Self::entry_name(format);
        backend.set_entry(&target, key)
    }

    pub fn resolve_with<Fe>(
        format: ApiFormat,
        backend: &dyn SecretBackend,
        env_lookup: Fe,
    ) -> (Option<ResolvedSecret>, Option<SecretError>)
    where
        Fe: Fn(&str) -> Option<String>,
    {
        let target = Self::entry_name(format);
        let mut keychain_err = None;
        match backend.get_entry(&target) {
            Ok(Some(secret)) if !secret.trim().is_empty() => {
                return (
                    Some(ResolvedSecret {
                        value: secret,
                        source: SecretSource::Keychain,
                    }),
                    None,
                );
            }
            Ok(_) => {}
            Err(err) => {
                keychain_err = Some(err);
            }
        }

        let var = Self::env_var_name(format);
        if let Some(val) = env_lookup(var) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return (
                    Some(ResolvedSecret {
                        value: trimmed.to_owned(),
                        source: SecretSource::EnvVar(var),
                    }),
                    keychain_err,
                );
            }
        }

        (None, keychain_err)
    }

    pub fn mask_key(key: &str) -> String {
        let trimmed = key.trim();
        let len = trimmed.chars().count();
        if len == 0 {
            return String::from("(none)");
        }
        if len <= 8 {
            return String::from("••••••••");
        }
        let prefix: String = trimmed.chars().take(4).collect();
        let suffix: String = trimmed
            .chars()
            .rev()
            .take(4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        format!("{prefix}••••{suffix}")
    }
}

#[cfg(test)]
mod tests {
    use super::{KeychainStore, ResolvedSecret, SecretBackend, SecretError, SecretSource};
    use crate::providers::ApiFormat;
    use std::collections::HashMap;

    #[derive(Default)]
    struct MemoryKeychain {
        entries: HashMap<String, String>,
    }

    impl SecretBackend for MemoryKeychain {
        fn get_entry(&self, target: &str) -> Result<Option<String>, SecretError> {
            Ok(self.entries.get(target).cloned())
        }

        fn set_entry(&mut self, target: &str, secret: &str) -> Result<(), SecretError> {
            if secret.trim().is_empty() {
                self.entries.remove(target);
            } else {
                self.entries.insert(target.to_owned(), secret.trim().to_owned());
            }
            Ok(())
        }
    }

    #[test]
    fn masks_api_keys_safely() {
        assert_eq!(KeychainStore::mask_key(""), "(none)");
        assert_eq!(KeychainStore::mask_key("short"), "••••••••");
        assert_eq!(KeychainStore::mask_key("sk-or-v1-abcdef1234"), "sk-o••••1234");
    }

    #[test]
    fn entry_names_match_provider_contract() {
        assert_eq!(
            KeychainStore::entry_name(ApiFormat::OpenAiCompatible),
            "anu/openai-compatible"
        );
        assert_eq!(KeychainStore::entry_name(ApiFormat::Gemini), "anu/gemini");
        assert_eq!(
            KeychainStore::entry_name(ApiFormat::Anthropic),
            "anu/anthropic"
        );
    }

    #[test]
    fn keys_for_two_providers_do_not_overwrite_each_other() {
        let mut store = MemoryKeychain::default();
        KeychainStore::set_provider_key_with(
            &mut store,
            ApiFormat::OpenAiCompatible,
            "sk-openai-11111111",
        )
        .unwrap();
        KeychainStore::set_provider_key_with(&mut store, ApiFormat::Gemini, "AIza-gemini-22222222")
            .unwrap();

        let (openai, _) = KeychainStore::resolve_with(ApiFormat::OpenAiCompatible, &store, |_| None);
        let (gemini, _) = KeychainStore::resolve_with(ApiFormat::Gemini, &store, |_| None);

        assert_eq!(
            openai.map(|s| s.value),
            Some(String::from("sk-openai-11111111"))
        );
        assert_eq!(
            gemini.map(|s| s.value),
            Some(String::from("AIza-gemini-22222222"))
        );
    }

    #[test]
    fn missing_key_for_one_provider_never_falls_back_to_another_provider() {
        let mut store = MemoryKeychain::default();
        KeychainStore::set_provider_key_with(
            &mut store,
            ApiFormat::OpenAiCompatible,
            "sk-openai-only-1111",
        )
        .unwrap();

        // Only OPENAI_API_KEY and GEMINI_API_KEY exist; Anthropic has neither keychain nor env.
        let env = HashMap::from([
            ("OPENAI_API_KEY", "sk-openai-env-9999"),
            ("GEMINI_API_KEY", "AIza-gemini-env-8888"),
        ]);

        let (anthropic, _) = KeychainStore::resolve_with(ApiFormat::Anthropic, &store, |k| {
            env.get(k).map(|v| (*v).to_owned())
        });
        assert_eq!(anthropic, None);
    }

    #[test]
    fn prefers_keychain_over_env_var() {
        let mut store = MemoryKeychain::default();
        KeychainStore::set_provider_key_with(
            &mut store,
            ApiFormat::OpenAiCompatible,
            "sk-keychain-1234",
        )
        .unwrap();
        let env = HashMap::from([("OPENAI_API_KEY", "sk-env-fallback-9999")]);
        let (resolved, err) =
            KeychainStore::resolve_with(ApiFormat::OpenAiCompatible, &store, |k| {
                env.get(k).map(|v| (*v).to_owned())
            });
        assert!(err.is_none());
        assert_eq!(
            resolved,
            Some(ResolvedSecret {
                value: String::from("sk-keychain-1234"),
                source: SecretSource::Keychain,
            })
        );
    }

    #[test]
    fn falls_back_to_per_provider_env_var() {
        let store = MemoryKeychain::default();
        let env = HashMap::from([
            ("GEMINI_API_KEY", "AIzaSyExampleKey123456"),
            ("ANTHROPIC_API_KEY", "sk-ant-example-6789"),
        ]);

        let (gemini, _) = KeychainStore::resolve_with(ApiFormat::Gemini, &store, |k| {
            env.get(k).map(|v| (*v).to_owned())
        });
        assert_eq!(
            gemini,
            Some(ResolvedSecret {
                value: String::from("AIzaSyExampleKey123456"),
                source: SecretSource::EnvVar("GEMINI_API_KEY"),
            })
        );

        let (anthropic, _) = KeychainStore::resolve_with(ApiFormat::Anthropic, &store, |k| {
            env.get(k).map(|v| (*v).to_owned())
        });
        assert_eq!(
            anthropic,
            Some(ResolvedSecret {
                value: String::from("sk-ant-example-6789"),
                source: SecretSource::EnvVar("ANTHROPIC_API_KEY"),
            })
        );
    }
}
