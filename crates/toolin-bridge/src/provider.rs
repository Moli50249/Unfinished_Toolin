use std::{collections::HashMap, path::PathBuf};

use axum::http::Uri;
use serde::Deserialize;
use tokio::process::Command;
use zeroize::Zeroizing;

#[derive(Deserialize, Default)]
struct Config {
    model: Option<String>,
    model_provider: Option<String>,
    #[serde(default)]
    model_providers: HashMap<String, ProviderConfig>,
}

#[derive(Deserialize)]
struct ProviderConfig {
    base_url: Option<String>,
    wire_api: Option<String>,
    requires_openai_auth: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Provider {
    id: String,
    base_url: String,
    model: Option<String>,
}

impl Provider {
    pub fn load() -> Option<Self> {
        let home = std::env::var_os("CODEX_HOME").or_else(|| {
            std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .map(|home| PathBuf::from(home).join(".codex").into_os_string())
        })?;
        let path = PathBuf::from(home).join("config.toml");
        match std::fs::read_to_string(path) {
            Ok(raw) => Self::parse(&Zeroizing::new(raw)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::parse(""),
            Err(_) => None,
        }
    }

    fn parse(raw: &str) -> Option<Self> {
        let config: Config = toml::from_str(raw).ok()?;
        let id = config.model_provider.unwrap_or_else(|| "openai".into());
        if id.len() > 64
            || id.is_empty()
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        {
            return None;
        }
        if config.model.as_ref().is_some_and(|model| {
            model.is_empty()
                || model.len() > 128
                || !model
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_.:/".contains(&c))
        }) {
            return None;
        }
        let base = if id == "openai" {
            "https://api.openai.com/v1".into()
        } else {
            let selected = config.model_providers.get(&id)?;
            if selected.requires_openai_auth == Some(true)
                || selected
                    .wire_api
                    .as_deref()
                    .is_some_and(|wire| wire != "responses")
            {
                return None;
            }
            selected.base_url.as_ref()?.clone()
        };
        let base_url = base.trim_end_matches('/').to_owned();
        let uri: Uri = base_url.parse().ok()?;
        if base_url.len() > 512
            || uri.scheme_str() != Some("https")
            || uri.host().is_none()
            || uri.query().is_some()
            || base_url.contains('@')
            || base_url.contains('#')
        {
            return None;
        }
        Some(Self {
            id,
            base_url,
            model: config.model,
        })
    }

    pub fn models_url(&self) -> String {
        format!("{}/models", self.base_url)
    }

    #[cfg(test)]
    pub fn official_fixture() -> Self {
        Self::parse("").unwrap()
    }

    pub fn host(&self) -> &str {
        self.base_url
            .trim_start_matches("https://")
            .split('/')
            .next()
            .unwrap_or("")
    }

    pub fn configure(&self, command: &mut Command, key: &str) {
        command
            .env_remove("OPENAI_API_KEY")
            .env_remove("CODEX_API_KEY")
            .env_remove("CODEX_ACCESS_TOKEN")
            .env_remove("OPENAI_IDENTITY_TOKEN_FILE")
            .env_remove("OPENAI_IDENTITY_TOKEN")
            .env_remove("OPENAI_BASE_URL")
            .env_remove("TOOLIN_PROVIDER_API_KEY");
        let quoted = |value: &str| serde_json::to_string(value).expect("string serialization");
        if let Some(model) = &self.model {
            command.args(["-m", model]);
        }
        command.args(["-c", &format!("model_provider={}", quoted(&self.id))]);
        if self.id == "openai" {
            command.args(["-c", "openai_base_url=\"https://api.openai.com/v1\""]);
            if !key.is_empty() {
                command.env("CODEX_API_KEY", key);
            }
        } else {
            let prefix = format!("model_providers.{}.", self.id);
            for (field, value) in [
                ("name", "\"Toolin\"".to_string()),
                ("base_url", quoted(&self.base_url)),
                ("env_key", "\"TOOLIN_PROVIDER_API_KEY\"".into()),
                ("wire_api", "\"responses\"".into()),
                ("requires_openai_auth", "false".into()),
                ("supports_websockets", "false".into()),
            ] {
                command.args(["-c", &format!("{prefix}{field}={value}")]);
            }
            if !key.is_empty() {
                command.env("TOOLIN_PROVIDER_API_KEY", key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_provider_copies_only_connection_metadata_and_injects_the_phone_key() {
        let fixture = r#"model = "fixture-model"
model_provider = "custom"
[model_providers.custom]
base_url = "https://example.test/v1/"
wire_api = "responses"
experimental_bearer_token = "ignored-desktop-key"
requires_openai_auth = false"#;
        let target = Provider::parse(fixture).unwrap();
        assert_eq!(target.models_url(), "https://example.test/v1/models");
        assert_eq!(target.host(), "example.test");
        let mut cmd = Command::new("codex");
        target.configure(&mut cmd, "fixture-phone-key");
        let args = cmd
            .as_std()
            .get_args()
            .map(|arg| arg.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(args.contains("model_providers.custom.base_url=\"https://example.test/v1\""));
        assert!(args.contains("fixture-model"));
        assert!(!args.contains("ignored-desktop-key"));
        assert!(!args.contains("fixture-phone-key"));
        assert_eq!(
            cmd.as_std()
                .get_envs()
                .find(|(k, _)| *k == "TOOLIN_PROVIDER_API_KEY")
                .unwrap()
                .1
                .unwrap(),
            "fixture-phone-key"
        );
        assert!(
            Provider::parse(&fixture.replace("https://example.test", "http://example.test"))
                .is_none()
        );
        assert!(Provider::parse(
            &fixture.replace("https://example.test", "https://name@example.test")
        )
        .is_none());
    }

    #[test]
    fn official_provider_remains_on_official_host() {
        let target = Provider::parse("").unwrap();
        assert_eq!(target.models_url(), "https://api.openai.com/v1/models");
        let mut cmd = Command::new("codex");
        target.configure(&mut cmd, "fixture-key");
        assert_eq!(
            cmd.as_std()
                .get_envs()
                .find(|(k, _)| *k == "CODEX_API_KEY")
                .unwrap()
                .1
                .unwrap(),
            "fixture-key"
        );
    }
}
