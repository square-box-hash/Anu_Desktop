//! OS keychain & environment secret management via the `keyring` crate.
//!
//! API keys live strictly in the OS credential store (Windows Credential Manager,
//! macOS Keychain, Linux Secret Service / keyutils) or runtime environment
//! variables, and are never hardcoded or written to SQLite, logs, or exports.

use crate::providers::ApiFormat;
use keyring::Entry;
use thiserror::Error;

const SERVICE_NAME: &str = "anu-desktop";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretSource {
    Keychain,
    EnvVar(&'static str),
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

pub struct KeychainStore;

impl KeychainStore {
    pub fn set_provider_key(provider_id: &str, key: &str) -> Result<(), SecretError> {
        let entry = Entry::new(SERVICE_NAME, &format!("provider.{provider_id}"))?;
        if key.trim().is_empty() {
            let _ = entry.delete_credential();
            return Ok(());
        }
        entry.set_password(key.trim())?;
        Ok(())
    }

    pub fn get_provider_key(provider_id: &str) -> Result<Option<String>, SecretError> {
        let entry = Entry::new(SERVICE_NAME, &format!("provider.{provider_id}"))?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(SecretError::Keyring(err)),
        }
    }

    /// Environment variable names checked (in priority order) when no OS keychain
    /// entry exists for the active provider format.
    pub fn env_var_candidates(format: ApiFormat) -> &'static [&'static str] {
        match format {
            ApiFormat::OpenAiCompatible => &["ANU_API_KEY", "OPENROUTER_API_KEY", "OPENAI_API_KEY"],
            ApiFormat::Gemini => &["ANU_API_KEY", "GEMINI_API_KEY", "GOOGLE_API_KEY"],
            ApiFormat::Anthropic => &["ANU_API_KEY", "ANTHROPIC_API_KEY"],
        }
    }

    /// Looks up an API key from the OS keychain first, falling back to runtime
    /// environment variables if no keychain entry exists or the keychain is
    /// unavailable in the current session.
    pub fn resolve_provider_key(
        provider_id: &str,
        format: ApiFormat,
    ) -> (Option<ResolvedSecret>, Option<SecretError>) {
        Self::resolve_with(provider_id, format, Self::get_provider_key, |var| {
            std::env::var(var).ok()
        })
    }

    fn resolve_with<Fk, Fe>(
        provider_id: &str,
        format: ApiFormat,
        keychain_lookup: Fk,
        env_lookup: Fe,
    ) -> (Option<ResolvedSecret>, Option<SecretError>)
    where
        Fk: FnOnce(&str) -> Result<Option<String>, SecretError>,
        Fe: Fn(&str) -> Option<String>,
    {
        let mut keychain_err = None;
        match keychain_lookup(provider_id) {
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

        for &var in Self::env_var_candidates(format) {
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
    use super::{KeychainStore, ResolvedSecret, SecretError, SecretSource};
    use crate::providers::ApiFormat;
    use std::collections::HashMap;

    #[test]
    fn masks_api_keys_safely() {
        assert_eq!(KeychainStore::mask_key(""), "(none)");
        assert_eq!(KeychainStore::mask_key("short"), "••••••••");
        assert_eq!(KeychainStore::mask_key("sk-or-v1-abcdef1234"), "sk-o••••1234");
    }

    #[test]
    fn prefers_keychain_over_env_var() {
        let env = HashMap::from([("OPENROUTER_API_KEY", "sk-env-fallback-9999")]);
        let (resolved, err) = KeychainStore::resolve_with(
            "spike-primary",
            ApiFormat::OpenAiCompatible,
            |_| Ok(Some(String::from("sk-keychain-1234"))),
            |k| env.get(k).map(|v| (*v).to_owned()),
        );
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
    fn falls_back_to_format_env_var_when_keychain_empty_or_unavailable() {
        let env = HashMap::from([
            ("GEMINI_API_KEY", "AIzaSyExampleKey123456"),
            ("ANTHROPIC_API_KEY", "sk-ant-example-6789"),
        ]);

        let (gemini, err_g) = KeychainStore::resolve_with(
            "spike-primary",
            ApiFormat::Gemini,
            |_| Ok(None),
            |k| env.get(k).map(|v| (*v).to_owned()),
        );
        assert!(err_g.is_none());
        assert_eq!(
            gemini,
            Some(ResolvedSecret {
                value: String::from("AIzaSyExampleKey123456"),
                source: SecretSource::EnvVar("GEMINI_API_KEY"),
            })
        );

        let (anthropic, err_a) = KeychainStore::resolve_with(
            "spike-primary",
            ApiFormat::Anthropic,
            |_| Err(SecretError::Keyring(keyring::Error::NoEntry)),
            |k| env.get(k).map(|v| (*v).to_owned()),
        );
        assert!(err_a.is_some());
        assert_eq!(
            anthropic,
            Some(ResolvedSecret {
                value: String::from("sk-ant-example-6789"),
                source: SecretSource::EnvVar("ANTHROPIC_API_KEY"),
            })
        );
    }
}
