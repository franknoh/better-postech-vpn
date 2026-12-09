//! Versioned user configuration stored as TOML.

use std::fs;
use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::rules::{
    BUILTIN_RULES, Rule, RuleAction, RuleError, RuleKind, RuleOrigin, RuleTarget, builtin_rule,
    suggest_rule_id,
};
use crate::{OFFICIAL_SERVER_HOST, OFFICIAL_SERVER_PROTOCOL};

/// Current configuration schema version.
pub const CONFIG_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub server: ServerConfig,
    #[serde(default)]
    pub routing: RoutingConfig,
    #[serde(default)]
    pub connection: ConnectionConfig,
    #[serde(default)]
    pub appearance: AppearanceConfig,
    #[serde(default)]
    pub account: AccountConfig,
}

fn default_version() -> u32 {
    CONFIG_VERSION
}

impl Default for Config {
    fn default() -> Self {
        Config {
            version: CONFIG_VERSION,
            server: ServerConfig::default(),
            routing: RoutingConfig::default(),
            connection: ConnectionConfig::default(),
            appearance: AppearanceConfig::default(),
            account: AccountConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ServerConfig {
    pub host: String,
    pub protocol: String,
}

impl Default for ServerConfig {
    fn default() -> Self {
        ServerConfig {
            host: OFFICIAL_SERVER_HOST.to_string(),
            protocol: OFFICIAL_SERVER_PROTOCOL.to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutingMode {
    #[default]
    Split,
    Full,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoutingConfig {
    #[serde(default)]
    pub mode: RoutingMode,
    /// Action for destinations matched by no rule in split mode.
    #[serde(default = "default_direct")]
    pub default_action: RuleAction,
    #[serde(default = "default_rule_states")]
    pub default_rules: Vec<DefaultRuleState>,
    #[serde(default)]
    pub custom_rules: Vec<CustomRule>,
}

fn default_direct() -> RuleAction {
    RuleAction::Direct
}

fn default_rule_states() -> Vec<DefaultRuleState> {
    BUILTIN_RULES
        .iter()
        .map(|r| DefaultRuleState {
            id: r.id.to_string(),
            enabled: true,
        })
        .collect()
}

impl Default for RoutingConfig {
    fn default() -> Self {
        RoutingConfig {
            mode: RoutingMode::Split,
            default_action: RuleAction::Direct,
            default_rules: default_rule_states(),
            custom_rules: Vec::new(),
        }
    }
}

/// Persisted enabled state of a built-in rule. The definition lives in code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefaultRuleState {
    pub id: String,
    pub enabled: bool,
}

/// A user-defined rule as stored on disk. `value` is kept verbatim so that an
/// invalid hand-edited value is preserved and reported instead of dropped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomRule {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: RuleKind,
    pub value: String,
    pub action: RuleAction,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

impl CustomRule {
    pub fn target(&self) -> Result<RuleTarget, RuleError> {
        RuleTarget::parse_as(self.kind, &self.value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionConfig {
    #[serde(default = "default_true")]
    pub auto_reconnect: bool,
    #[serde(default)]
    pub connect_on_startup: bool,
    #[serde(default = "default_true")]
    pub minimize_to_tray: bool,
}

impl Default for ConnectionConfig {
    fn default() -> Self {
        ConnectionConfig {
            auto_reconnect: true,
            connect_on_startup: false,
            minimize_to_tray: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    System,
    Ko,
    En,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AppearanceConfig {
    #[serde(default)]
    pub theme: Theme,
    #[serde(default)]
    pub language: Language,
}

/// Non-secret account information. Passwords live only in the OS keyring.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AccountConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default)]
    pub remember_password: bool,
    /// The second-factor method last chosen, as offered by the server (e.g. "SMTP").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mfa_method: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read {path}: {source}")]
    Read {
        path: String,
        source: std::io::Error,
    },
    #[error("cannot write {path}: {source}")]
    Write {
        path: String,
        source: std::io::Error,
    },
    #[error("configuration is not valid TOML: {0}")]
    Parse(String),
    #[error("configuration version {0} is newer than this application supports ({CONFIG_VERSION})")]
    UnsupportedVersion(u32),
    #[error(
        "only the official POSTECH VPN server ({OFFICIAL_SERVER_HOST}, protocol {OFFICIAL_SERVER_PROTOCOL}) is supported"
    )]
    UnsupportedServer,
    #[error(transparent)]
    Rule(#[from] RuleError),
}

/// A non-fatal problem found in the configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleIssue {
    pub rule_id: String,
    pub message: String,
}

impl Config {
    /// Parses TOML and normalizes built-in rule states.
    pub fn from_toml(text: &str) -> Result<Config, ConfigError> {
        let mut cfg: Config =
            toml::from_str(text).map_err(|e| ConfigError::Parse(e.to_string()))?;
        if cfg.version > CONFIG_VERSION {
            return Err(ConfigError::UnsupportedVersion(cfg.version));
        }
        cfg.version = CONFIG_VERSION;
        cfg.validate_server()?;
        cfg.normalize();
        Ok(cfg)
    }

    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).expect("configuration serializes")
    }

    /// Loads the configuration, returning defaults when the file is absent.
    pub fn load(path: &Path) -> Result<Config, ConfigError> {
        match fs::read_to_string(path) {
            Ok(text) => Config::from_toml(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(source) => Err(ConfigError::Read {
                path: path.display().to_string(),
                source,
            }),
        }
    }

    /// Writes the configuration atomically (temporary file + rename).
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        let err = |source| ConfigError::Write {
            path: path.display().to_string(),
            source,
        };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(err)?;
        }
        let tmp = path.with_extension("toml.tmp");
        {
            let mut f = fs::File::create(&tmp).map_err(err)?;
            f.write_all(self.to_toml().as_bytes()).map_err(err)?;
            f.sync_all().map_err(err)?;
        }
        fs::rename(&tmp, path).map_err(err)?;
        Ok(())
    }

    fn validate_server(&self) -> Result<(), ConfigError> {
        let host = self
            .server
            .host
            .trim()
            .trim_end_matches('.')
            .to_ascii_lowercase();
        if host != OFFICIAL_SERVER_HOST
            || !self
                .server
                .protocol
                .eq_ignore_ascii_case(OFFICIAL_SERVER_PROTOCOL)
        {
            return Err(ConfigError::UnsupportedServer);
        }
        Ok(())
    }

    /// Ensures every built-in rule has exactly one persisted state entry and
    /// drops entries for unknown identifiers.
    fn normalize(&mut self) {
        let mut states = Vec::with_capacity(BUILTIN_RULES.len());
        for b in BUILTIN_RULES.iter() {
            let enabled = self
                .routing
                .default_rules
                .iter()
                .find(|s| s.id == b.id)
                .map(|s| s.enabled)
                .unwrap_or(true);
            states.push(DefaultRuleState {
                id: b.id.to_string(),
                enabled,
            });
        }
        self.routing.default_rules = states;
        self.server.host = OFFICIAL_SERVER_HOST.to_string();
        self.server.protocol = OFFICIAL_SERVER_PROTOCOL.to_string();
    }

    /// All rules in display order: built-in first, then custom. Custom rules
    /// with invalid values are omitted here and reported by [`Self::rule_issues`].
    pub fn rules(&self) -> Vec<Rule> {
        let mut out: Vec<Rule> = BUILTIN_RULES
            .iter()
            .map(|b| Rule {
                id: b.id.to_string(),
                origin: RuleOrigin::Builtin,
                target: b.target(),
                action: b.action,
                enabled: self.builtin_enabled(b.id),
            })
            .collect();
        for c in &self.routing.custom_rules {
            if let Ok(target) = c.target() {
                out.push(Rule {
                    id: c.id.clone(),
                    origin: RuleOrigin::Custom,
                    target,
                    action: c.action,
                    enabled: c.enabled,
                });
            }
        }
        out
    }

    pub fn rule_issues(&self) -> Vec<RuleIssue> {
        let mut issues = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for c in &self.routing.custom_rules {
            if let Err(e) = c.target() {
                issues.push(RuleIssue {
                    rule_id: c.id.clone(),
                    message: e.to_string(),
                });
            }
            if builtin_rule(&c.id).is_some() || !seen.insert(c.id.clone()) {
                issues.push(RuleIssue {
                    rule_id: c.id.clone(),
                    message: "duplicate rule identifier".to_string(),
                });
            }
        }
        issues
    }

    pub fn builtin_enabled(&self, id: &str) -> bool {
        self.routing
            .default_rules
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.enabled)
            .unwrap_or(true)
    }

    /// Enables or disables a rule of either origin.
    pub fn set_rule_enabled(&mut self, id: &str, enabled: bool) -> Result<(), RuleError> {
        if builtin_rule(id).is_some() {
            if let Some(s) = self.routing.default_rules.iter_mut().find(|s| s.id == id) {
                s.enabled = enabled;
            } else {
                self.routing.default_rules.push(DefaultRuleState {
                    id: id.to_string(),
                    enabled,
                });
            }
            return Ok(());
        }
        let rule = self
            .routing
            .custom_rules
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or_else(|| RuleError::UnknownRule(id.to_string()))?;
        rule.enabled = enabled;
        Ok(())
    }

    /// Adds a custom rule after validation. Returns the new rule.
    pub fn add_custom_rule(
        &mut self,
        value: &str,
        action: RuleAction,
    ) -> Result<CustomRule, RuleError> {
        let target = RuleTarget::parse(value)?;
        self.ensure_not_duplicate(&target, action, None)?;
        let existing: Vec<&str> = self
            .routing
            .custom_rules
            .iter()
            .map(|r| r.id.as_str())
            .collect();
        let rule = CustomRule {
            id: suggest_rule_id(&target, &existing),
            kind: target.kind(),
            value: target.canonical(),
            action,
            enabled: true,
        };
        self.routing.custom_rules.push(rule.clone());
        Ok(rule)
    }

    /// Edits a custom rule's value and action. Its identifier is stable.
    pub fn update_custom_rule(
        &mut self,
        id: &str,
        value: &str,
        action: RuleAction,
    ) -> Result<CustomRule, RuleError> {
        if builtin_rule(id).is_some() {
            return Err(RuleError::BuiltinImmutable(id.to_string()));
        }
        let target = RuleTarget::parse(value)?;
        self.ensure_not_duplicate(&target, action, Some(id))?;
        let rule = self
            .routing
            .custom_rules
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or_else(|| RuleError::UnknownRule(id.to_string()))?;
        rule.kind = target.kind();
        rule.value = target.canonical();
        rule.action = action;
        Ok(rule.clone())
    }

    pub fn remove_custom_rule(&mut self, id: &str) -> Result<(), RuleError> {
        if builtin_rule(id).is_some() {
            return Err(RuleError::BuiltinImmutable(id.to_string()));
        }
        let before = self.routing.custom_rules.len();
        self.routing.custom_rules.retain(|r| r.id != id);
        if self.routing.custom_rules.len() == before {
            return Err(RuleError::UnknownRule(id.to_string()));
        }
        Ok(())
    }

    /// Restores both built-in rules to enabled and removes all custom rules.
    pub fn reset_rules(&mut self) {
        self.routing.default_rules = default_rule_states();
        self.routing.custom_rules.clear();
    }

    fn ensure_not_duplicate(
        &self,
        target: &RuleTarget,
        action: RuleAction,
        skip_id: Option<&str>,
    ) -> Result<(), RuleError> {
        let dup_builtin = BUILTIN_RULES
            .iter()
            .any(|b| &b.target() == target && b.action == action);
        let dup_custom = self.routing.custom_rules.iter().any(|r| {
            Some(r.id.as_str()) != skip_id
                && r.action == action
                && r.target().ok().as_ref() == Some(target)
        });
        if dup_builtin || dup_custom {
            return Err(RuleError::Duplicate(target.display()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
[server]
host = "vpn.postech.ac.kr"
protocol = "f5"

[routing]
mode = "split"
default_action = "direct"

[[routing.default_rules]]
id = "postech-cidr"
enabled = true

[[routing.default_rules]]
id = "postech-domain"
enabled = false

[[routing.default_rules]]
id = "removed-in-a-future-version"
enabled = true

[[routing.custom_rules]]
id = "example"
type = "domain"
value = "*.example.com"
action = "vpn"
enabled = true

[[routing.custom_rules]]
id = "external-campus-service"
type = "domain"
value = "example.postech.ac.kr"
action = "direct"
enabled = true

[[routing.custom_rules]]
id = "excluded-network"
type = "cidr"
value = "141.223.10.0/24"
action = "direct"
enabled = true

[connection]
auto_reconnect = true
connect_on_startup = false
minimize_to_tray = true

[appearance]
theme = "system"
language = "system"
"#;

    #[test]
    fn parses_documented_format() {
        let cfg = Config::from_toml(SAMPLE).unwrap();
        assert_eq!(cfg.routing.mode, RoutingMode::Split);
        assert!(cfg.builtin_enabled("postech-cidr"));
        assert!(!cfg.builtin_enabled("postech-domain"));
        assert_eq!(
            cfg.routing.default_rules.len(),
            2,
            "unknown built-in ids are dropped"
        );
        assert_eq!(cfg.routing.custom_rules.len(), 3);
        assert_eq!(cfg.rules().len(), 5);
        assert!(cfg.rule_issues().is_empty());
    }

    #[test]
    fn defaults_when_empty() {
        let cfg = Config::from_toml("").unwrap();
        assert_eq!(cfg, Config::default());
        assert!(cfg.connection.auto_reconnect && cfg.connection.minimize_to_tray);
        assert!(!cfg.connection.connect_on_startup);
        assert!(BUILTIN_RULES.iter().all(|b| cfg.builtin_enabled(b.id)));
    }

    #[test]
    fn roundtrip_preserves_values() {
        let cfg = Config::from_toml(SAMPLE).unwrap();
        let again = Config::from_toml(&cfg.to_toml()).unwrap();
        assert_eq!(cfg, again);
    }

    #[test]
    fn rejects_other_servers_and_future_versions() {
        assert!(matches!(
            Config::from_toml("[server]\nhost = \"vpn.example.com\"\nprotocol = \"f5\""),
            Err(ConfigError::UnsupportedServer)
        ));
        assert!(matches!(
            Config::from_toml("version = 99"),
            Err(ConfigError::UnsupportedVersion(99))
        ));
    }

    #[test]
    fn builtin_definitions_cannot_be_changed() {
        let mut cfg = Config::default();
        assert!(matches!(
            cfg.update_custom_rule("postech-cidr", "10.0.0.0/8", RuleAction::Vpn),
            Err(RuleError::BuiltinImmutable(_))
        ));
        assert!(matches!(
            cfg.remove_custom_rule("postech-domain"),
            Err(RuleError::BuiltinImmutable(_))
        ));
        cfg.set_rule_enabled("postech-cidr", false).unwrap();
        assert!(!cfg.builtin_enabled("postech-cidr"));
        // A hand-edited custom rule claiming a built-in id is reported, not applied as built-in.
        let cfg = Config::from_toml("[[routing.custom_rules]]\nid = \"postech-cidr\"\ntype = \"cidr\"\nvalue = \"0.0.0.0/0\"\naction = \"vpn\"\n").unwrap();
        assert_eq!(cfg.rule_issues().len(), 1);
        let builtin = cfg
            .rules()
            .into_iter()
            .find(|r| r.origin == RuleOrigin::Builtin && r.id == "postech-cidr")
            .unwrap();
        assert_eq!(builtin.target.canonical(), "141.223.0.0/16");
    }

    #[test]
    fn custom_rule_crud() {
        let mut cfg = Config::default();
        let r = cfg
            .add_custom_rule(" *.Example.com. ", RuleAction::Vpn)
            .unwrap();
        assert_eq!(r.value, "*.example.com");
        assert_eq!(r.kind, RuleKind::Domain);
        assert!(matches!(
            cfg.add_custom_rule("*.example.com", RuleAction::Vpn),
            Err(RuleError::Duplicate(_))
        ));
        assert!(matches!(
            cfg.add_custom_rule("141.223.0.0/16", RuleAction::Vpn),
            Err(RuleError::Duplicate(_))
        ));
        let edited = cfg
            .update_custom_rule(&r.id, "10.0.0.1", RuleAction::Direct)
            .unwrap();
        assert_eq!(edited.id, r.id, "identifier is stable across edits");
        assert_eq!(edited.value, "10.0.0.1/32");
        assert_eq!(edited.kind, RuleKind::Cidr);
        cfg.set_rule_enabled(&r.id, false).unwrap();
        assert!(!cfg.routing.custom_rules[0].enabled);
        cfg.remove_custom_rule(&r.id).unwrap();
        assert!(cfg.routing.custom_rules.is_empty());
    }

    #[test]
    fn invalid_hand_edited_rules_are_reported() {
        let cfg = Config::from_toml("[[routing.custom_rules]]\nid = \"bad\"\ntype = \"cidr\"\nvalue = \"*.example.com\"\naction = \"vpn\"\n").unwrap();
        assert_eq!(cfg.rule_issues().len(), 1);
        assert_eq!(cfg.rules().len(), 2);
    }

    #[test]
    fn reset_restores_defaults() {
        let mut cfg = Config::default();
        cfg.add_custom_rule("example.com", RuleAction::Vpn).unwrap();
        cfg.set_rule_enabled("postech-domain", false).unwrap();
        cfg.reset_rules();
        assert_eq!(
            cfg.routing,
            RoutingConfig {
                mode: cfg.routing.mode,
                ..RoutingConfig::default()
            }
        );
    }

    #[test]
    fn save_and_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/config.toml");
        let mut cfg = Config::default();
        cfg.add_custom_rule("*.example.com", RuleAction::Vpn)
            .unwrap();
        cfg.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), cfg);
        assert_eq!(
            Config::load(&dir.path().join("missing.toml")).unwrap(),
            Config::default()
        );
    }
}
