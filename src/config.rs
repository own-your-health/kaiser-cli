//! Non-secret settings (`~/.config/kp/config.json`): the redirect port, a
//! test server's FHIR base, and the profiles, one per kp.org account, each
//! with the members it signed in. The client id and secret Kaiser issues are
//! credentials under Kaiser's developer terms, so they live in kp's vault
//! (`kp auth set-credential`), never here; so do the sign-ins' tokens.

use pk_cli_config::profile::Profiles;
use pk_cli_core::CliError;
use serde::{Deserialize, Serialize};

use crate::kaiser::FHIR_BASE;
use crate::session::Context;

/// The loopback port the sign-in's redirect comes back to. Kaiser matches the
/// redirect URI registered in its developer portal, so the port is fixed.
pub const DEFAULT_REDIRECT_PORT: u16 = 7469;
pub const REDIRECT_PATH: &str = "/callback";
pub const REDIRECT_HOST: &str = "127.0.0.1";

pub const KEYS: &str = "redirect_port, fhir_base";

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub redirect_port: Option<u16>,
    /// Another FHIR base: a test server on this machine
    /// (`http://127.0.0.1:<port>`, the sandbox's only), or Kaiser's if it
    /// moves (https on kp.org).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fhir_base: Option<String>,
    /// Retired: the sandbox is its own organization now. Kept so a file that
    /// still has it is refused with that news instead of read as production.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<serde_json::Value>,
    /// One per kp.org account (`adult1`), each with its [`ProfileSettings`].
    #[serde(default, skip_serializing_if = "Profiles::is_empty")]
    pub profiles: Profiles,
}

/// A profile's settings: the members its kp.org account signed in, one per
/// (organization, member). Their tokens are in the vault, as
/// `<storage name>/<organization>/<member>`.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct ProfileSettings {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub grants: Vec<Context>,
}

impl ProfileSettings {
    /// Insert or replace the grant for the same (organization, member).
    pub fn upsert(&mut self, context: Context) {
        self.remove(&context.organization, &context.id);
        self.grants.push(context);
    }

    pub fn remove(&mut self, organization: &str, id: &str) {
        self.grants
            .retain(|c| !(c.organization == organization && c.id == id));
    }

    /// The grant of `context`'s organization and member.
    pub fn find(&self, context: &Context) -> Option<&Context> {
        self.grants
            .iter()
            .find(|c| c.account() == context.account())
    }
}

const ENVIRONMENT_RETIRED: &str = "the sandbox is its own organization: pass `--org kaiser-health-plan-sandbox` (or `--org sandbox`) to `auth login`, `patients list`, `records export` and `api`";

impl Config {
    /// Refuses a file that still carries a retired key.
    pub fn check(&self) -> Result<(), CliError> {
        if self.environment.is_some() {
            return Err(CliError::Usage(format!(
                "the config's `environment` key is retired; {ENVIRONMENT_RETIRED}"
            ))
            .with_remedy("run `kp config unset environment`"));
        }
        Ok(())
    }

    pub fn redirect_port(&self) -> u16 {
        self.redirect_port.unwrap_or(DEFAULT_REDIRECT_PORT)
    }

    /// `http://127.0.0.1:<port>/callback`, the URI registered with Kaiser.
    pub fn redirect_uri(&self) -> String {
        format!(
            "http://{REDIRECT_HOST}:{}{REDIRECT_PATH}",
            self.redirect_port()
        )
    }

    pub fn fhir_base(&self) -> String {
        pk_med_fhir::normalize_base(self.fhir_base.as_deref().unwrap_or(FHIR_BASE))
    }

    pub fn set(&mut self, key: &str, value: &str) -> Result<(), CliError> {
        match key {
            "redirect_port" => {
                let port: u16 = value.parse().ok().filter(|p| *p >= 1024).ok_or_else(|| {
                    CliError::Usage(format!("`{value}` is not a port from 1024 to 65535"))
                })?;
                self.redirect_port = Some(port);
            }
            "fhir_base" => {
                pk_cli_core::transport::require_secure_url(value)?;
                if !(crate::kaiser::is_kaiser(value) || crate::kaiser::is_loopback(value)) {
                    return Err(CliError::Usage(
                        "fhir_base is Kaiser's (https on kp.org) or a test server on this machine; kp signs in nowhere else".into(),
                    ));
                }
                self.fhir_base = Some(pk_med_fhir::normalize_base(value));
            }
            "environment" => {
                return Err(CliError::Usage(format!(
                    "`environment` is retired; {ENVIRONMENT_RETIRED}"
                )))
            }
            other => return Err(unknown(other)),
        }
        Ok(())
    }

    pub fn unset(&mut self, key: &str) -> Result<(), CliError> {
        match key {
            "redirect_port" => self.redirect_port = None,
            "fhir_base" => self.fhir_base = None,
            "environment" => self.environment = None,
            other => return Err(unknown(other)),
        }
        Ok(())
    }
}

fn unknown(key: &str) -> CliError {
    CliError::Usage(format!("unknown config key `{key}` (known: {KEYS})"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults() {
        let c = Config::default();
        assert_eq!(c.redirect_uri(), "http://127.0.0.1:7469/callback");
        assert_eq!(c.fhir_base(), FHIR_BASE);
    }

    #[test]
    fn keys_set_and_unset() {
        let mut c = Config::default();
        assert!(c.set("environment", "sandbox").is_err());
        c.set("redirect_port", "8123").unwrap();
        assert_eq!(c.redirect_uri(), "http://127.0.0.1:8123/callback");
        assert!(c.set("redirect_port", "80").is_err());
        assert!(c.set("fhir_base", "http://example.com/fhir").is_err());
        assert!(c.set("fhir_base", "https://example.com/fhir").is_err());
        c.set("fhir_base", "https://fhir.kp.org/r4").unwrap();
        c.set("fhir_base", "http://127.0.0.1:9/fhir/").unwrap();
        assert_eq!(c.fhir_base(), "http://127.0.0.1:9/fhir");
        c.unset("fhir_base").unwrap();
        assert_eq!(c.fhir_base(), FHIR_BASE);
        assert_eq!(c.set("nope", "x").unwrap_err().exit_code(), 2);
    }

    #[test]
    fn the_retired_environment_key_is_refused_until_unset() {
        let mut c: Config = serde_json::from_str(r#"{"environment":"sandbox"}"#).unwrap();
        let err = c.check().unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(
            err.to_string().contains("kaiser-health-plan-sandbox"),
            "{err}"
        );
        assert!(c
            .set("environment", "sandbox")
            .unwrap_err()
            .to_string()
            .contains("--org"));
        c.unset("environment").unwrap();
        c.check().unwrap();
        assert_eq!(serde_json::to_string(&c).unwrap(), "{}");
    }
}
