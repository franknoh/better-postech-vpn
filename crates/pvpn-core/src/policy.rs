//! Routing policy: rule precedence and decisions for individual destinations.
//!
//! Split-tunnel precedence (after VPN transport protection, see [`crate::plan`]):
//!
//! 1. Enabled matching custom *exclusion* rules select Direct.
//! 2. Enabled matching *inclusion* rules (built-in or custom) select VPN.
//! 3. Unmatched destinations use the default action (Direct).
//!
//! Disabled rules never participate. Full-tunnel mode routes everything through
//! the VPN and ignores split-tunnel rules (they are preserved, not applied).

use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use crate::config::{Config, RoutingMode};
use crate::rules::{Rule, RuleAction, RuleOrigin, RuleTarget, normalize_query_name};

/// A rule specification that travels over IPC. The receiver re-validates it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleSpec {
    pub id: String,
    pub origin: RuleOrigin,
    pub value: String,
    pub action: RuleAction,
    pub enabled: bool,
}

/// The routing configuration sent from a client to the network service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutingSpec {
    pub mode: RoutingMode,
    pub default_action: RuleAction,
    pub rules: Vec<RuleSpec>,
}

impl RoutingSpec {
    pub fn from_config(cfg: &Config) -> RoutingSpec {
        RoutingSpec {
            mode: cfg.routing.mode,
            default_action: cfg.routing.default_action,
            rules: cfg
                .rules()
                .into_iter()
                .map(|r| RuleSpec {
                    id: r.id,
                    origin: r.origin,
                    value: r.target.canonical(),
                    action: r.action,
                    enabled: r.enabled,
                })
                .collect(),
        }
    }
}

/// A compiled, validated routing policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutingPolicy {
    pub mode: RoutingMode,
    pub default_action: RuleAction,
    /// All valid rules, including disabled ones (kept for explanations).
    pub rules: Vec<Rule>,
}

impl RoutingPolicy {
    pub fn from_config(cfg: &Config) -> RoutingPolicy {
        RoutingPolicy {
            mode: cfg.routing.mode,
            default_action: cfg.routing.default_action,
            rules: cfg.rules(),
        }
    }

    /// Validates a spec received over IPC. Built-in rules are always taken
    /// from code: a spec can only change their enabled state.
    pub fn from_spec(spec: &RoutingSpec) -> Result<RoutingPolicy, crate::rules::RuleError> {
        let mut cfg = Config::default();
        cfg.routing.mode = spec.mode;
        cfg.routing.default_action = spec.default_action;
        for r in &spec.rules {
            match r.origin {
                RuleOrigin::Builtin => {
                    if crate::rules::builtin_rule(&r.id).is_some() {
                        cfg.set_rule_enabled(&r.id, r.enabled)?;
                    }
                }
                RuleOrigin::Custom => {
                    let target = RuleTarget::parse(&r.value)?;
                    if crate::rules::builtin_rule(&r.id).is_some() {
                        return Err(crate::rules::RuleError::BuiltinImmutable(r.id.clone()));
                    }
                    cfg.routing.custom_rules.push(crate::config::CustomRule {
                        id: r.id.clone(),
                        kind: target.kind(),
                        value: target.canonical(),
                        action: r.action,
                        enabled: r.enabled,
                    });
                }
            }
        }
        Ok(RoutingPolicy::from_config(&cfg))
    }

    pub fn active_rules(&self) -> impl Iterator<Item = &Rule> {
        self.rules.iter().filter(|r| r.enabled)
    }

    /// The most specific enabled rule with `action` matching the name.
    fn best_domain_match(&self, name: &str, action: RuleAction) -> Option<&Rule> {
        self.active_rules()
            .filter(|r| r.action == action && r.matches_domain(name))
            .max_by_key(|r| (r.specificity(), r.origin == RuleOrigin::Custom))
    }

    fn best_ip_match(&self, ip: IpAddr, action: RuleAction) -> Option<&Rule> {
        self.active_rules()
            .filter(|r| r.action == action && r.matches_ip(ip))
            .max_by_key(|r| (r.specificity(), r.origin == RuleOrigin::Custom))
    }

    /// Decision for a DNS name alone, used by the DNS service before the
    /// answer is known. Returns `None` when no domain rule matches.
    pub fn match_domain(&self, name: &str) -> Option<DomainMatch> {
        let n = normalize_query_name(name)?;
        if let Some(r) = self.best_domain_match(&n, RuleAction::Direct) {
            return Some(DomainMatch {
                rule_id: r.id.clone(),
                action: RuleAction::Direct,
            });
        }
        self.best_domain_match(&n, RuleAction::Vpn)
            .map(|r| DomainMatch {
                rule_id: r.id.clone(),
                action: RuleAction::Vpn,
            })
    }

    /// Full decision for a destination, given an optional name and an
    /// optional address. Exclusions on either the name or the address win.
    pub fn decide(&self, name: Option<&str>, ip: Option<IpAddr>) -> Decision {
        if self.mode == RoutingMode::Full {
            return Decision {
                action: RuleAction::Vpn,
                reason: DecisionReason::FullTunnel,
            };
        }
        let n = name.and_then(normalize_query_name);
        let excl = n
            .as_deref()
            .and_then(|n| self.best_domain_match(n, RuleAction::Direct))
            .or_else(|| ip.and_then(|ip| self.best_ip_match(ip, RuleAction::Direct)));
        if let Some(r) = excl {
            return Decision {
                action: RuleAction::Direct,
                reason: DecisionReason::Rule(MatchedRule::from(r)),
            };
        }
        let incl = n
            .as_deref()
            .and_then(|n| self.best_domain_match(n, RuleAction::Vpn))
            .or_else(|| ip.and_then(|ip| self.best_ip_match(ip, RuleAction::Vpn)));
        if let Some(r) = incl {
            return Decision {
                action: RuleAction::Vpn,
                reason: DecisionReason::Rule(MatchedRule::from(r)),
            };
        }
        Decision {
            action: self.default_action,
            reason: DecisionReason::Default,
        }
    }

    /// Domain patterns whose queries must pass through the local DNS service
    /// (inclusion and exclusion rules alike).
    pub fn dns_domains(&self) -> Vec<crate::rules::DomainPattern> {
        let mut out: Vec<_> = self
            .active_rules()
            .filter_map(|r| match &r.target {
                RuleTarget::Domain(p) => Some(p.clone()),
                RuleTarget::Cidr(_) => None,
            })
            .collect();
        out.sort_by_key(|a| a.to_string());
        out.dedup();
        out
    }

    /// Static conflicts between rules, for short warnings in the UI.
    pub fn conflicts(&self) -> Vec<RuleConflict> {
        let active: Vec<&Rule> = self.active_rules().collect();
        let mut out = Vec::new();
        for (i, a) in active.iter().enumerate() {
            for b in active.iter().skip(i + 1) {
                if a.target == b.target && a.action != b.action {
                    // Same value, opposite actions: the exclusion wins.
                    let (incl, excl) = if a.action == RuleAction::Vpn {
                        (a, b)
                    } else {
                        (b, a)
                    };
                    out.push(RuleConflict {
                        kind: ConflictKind::Contradiction,
                        rule_id: incl.id.clone(),
                        other_rule_id: excl.id.clone(),
                    });
                    continue;
                }
                for (x, y) in [(a, b), (b, a)] {
                    // An inclusion completely covered by an exclusion never applies.
                    if x.action == RuleAction::Direct
                        && y.action == RuleAction::Vpn
                        && x.target != y.target
                        && x.target.covers(&y.target)
                    {
                        out.push(RuleConflict {
                            kind: ConflictKind::Shadowed,
                            rule_id: y.id.clone(),
                            other_rule_id: x.id.clone(),
                        });
                    }
                }
            }
        }
        // Exclusions that cannot have any effect: nothing is routed through the
        // VPN that they could carve out. Only domain/CIDR overlap is visible
        // statically, so this is a hint, not an error.
        for x in active
            .iter()
            .filter(|r| r.action == RuleAction::Direct && r.origin == RuleOrigin::Custom)
        {
            let overlaps_inclusion = active.iter().any(|y| {
                y.action == RuleAction::Vpn
                    && y.target.kind() == x.target.kind()
                    && y.target.overlaps(&x.target)
            });
            let domain_exclusion = matches!(x.target, RuleTarget::Domain(_));
            if !overlaps_inclusion && !domain_exclusion && self.default_action == RuleAction::Direct
            {
                out.push(RuleConflict {
                    kind: ConflictKind::NoEffect,
                    rule_id: x.id.clone(),
                    other_rule_id: String::new(),
                });
            }
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DomainMatch {
    pub rule_id: String,
    pub action: RuleAction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchedRule {
    pub id: String,
    pub origin: RuleOrigin,
    pub value: String,
    pub action: RuleAction,
}

impl From<&Rule> for MatchedRule {
    fn from(r: &Rule) -> Self {
        MatchedRule {
            id: r.id.clone(),
            origin: r.origin,
            value: r.target.display(),
            action: r.action,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DecisionReason {
    FullTunnel,
    Rule(MatchedRule),
    Default,
    /// Traffic to the VPN server or other network-control destinations.
    Transport,
    /// The server asked for this destination to bypass the tunnel.
    ServerExcluded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    pub action: RuleAction,
    pub reason: DecisionReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictKind {
    /// Same value with both actions; the exclusion wins.
    Contradiction,
    /// An inclusion is fully covered by an exclusion and never applies.
    Shadowed,
    /// An exclusion that does not overlap any inclusion.
    NoEffect,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleConflict {
    pub kind: ConflictKind,
    pub rule_id: String,
    pub other_rule_id: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(rules: &[(&str, RuleAction)]) -> RoutingPolicy {
        let mut cfg = Config::default();
        for (v, a) in rules {
            cfg.add_custom_rule(v, *a).unwrap();
        }
        RoutingPolicy::from_config(&cfg)
    }

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn builtin_rules_route_campus_through_vpn() {
        let p = policy(&[]);
        assert_eq!(
            p.decide(Some("library.postech.ac.kr"), None).action,
            RuleAction::Vpn
        );
        assert_eq!(
            p.decide(None, Some(ip("141.223.1.1"))).action,
            RuleAction::Vpn
        );
        assert_eq!(
            p.decide(Some("www.google.com"), Some(ip("142.250.1.1")))
                .action,
            RuleAction::Direct
        );
        assert_eq!(
            p.decide(Some("www.google.com"), None).reason,
            DecisionReason::Default
        );
    }

    #[test]
    fn apex_domain_only_matches_through_cidr() {
        let p = policy(&[]);
        assert_eq!(
            p.decide(Some("postech.ac.kr"), None).action,
            RuleAction::Direct
        );
        let d = p.decide(Some("postech.ac.kr"), Some(ip("141.223.6.20")));
        assert_eq!(d.action, RuleAction::Vpn);
        assert!(matches!(d.reason, DecisionReason::Rule(ref m) if m.id == "postech-cidr"));
    }

    #[test]
    fn exclusions_beat_inclusions_including_builtins() {
        let p = policy(&[
            ("example.postech.ac.kr", RuleAction::Direct),
            ("141.223.10.0/24", RuleAction::Direct),
        ]);
        let d = p.decide(Some("example.postech.ac.kr"), Some(ip("141.223.5.5")));
        assert_eq!(d.action, RuleAction::Direct);
        assert_eq!(
            p.decide(None, Some(ip("141.223.10.7"))).action,
            RuleAction::Direct
        );
        assert_eq!(
            p.decide(None, Some(ip("141.223.11.7"))).action,
            RuleAction::Vpn
        );
        // A CIDR exclusion applies even when the name is included.
        assert_eq!(
            p.decide(Some("www.postech.ac.kr"), Some(ip("141.223.10.9")))
                .action,
            RuleAction::Direct
        );
    }

    #[test]
    fn disabled_rules_do_not_participate() {
        let mut cfg = Config::default();
        let r = cfg
            .add_custom_rule("141.223.10.0/24", RuleAction::Direct)
            .unwrap();
        cfg.set_rule_enabled(&r.id, false).unwrap();
        cfg.set_rule_enabled("postech-domain", false).unwrap();
        let p = RoutingPolicy::from_config(&cfg);
        assert_eq!(
            p.decide(None, Some(ip("141.223.10.7"))).action,
            RuleAction::Vpn
        );
        assert_eq!(
            p.decide(Some("www.postech.ac.kr"), None).action,
            RuleAction::Direct
        );
    }

    #[test]
    fn full_tunnel_ignores_rules() {
        let mut cfg = Config::default();
        cfg.add_custom_rule("example.com", RuleAction::Direct)
            .unwrap();
        cfg.routing.mode = RoutingMode::Full;
        let p = RoutingPolicy::from_config(&cfg);
        let d = p.decide(Some("example.com"), None);
        assert_eq!(
            (d.action, d.reason),
            (RuleAction::Vpn, DecisionReason::FullTunnel)
        );
    }

    #[test]
    fn most_specific_rule_is_reported() {
        let p = policy(&[("*.lib.postech.ac.kr", RuleAction::Vpn)]);
        let d = p.decide(Some("a.lib.postech.ac.kr"), None);
        assert!(
            matches!(d.reason, DecisionReason::Rule(ref m) if m.value == "*.lib.postech.ac.kr")
        );
    }

    #[test]
    fn spec_roundtrip_cannot_alter_builtins() {
        let cfg = Config::default();
        let mut spec = RoutingSpec::from_config(&cfg);
        spec.rules[0].value = "0.0.0.0/0".into();
        spec.rules[0].enabled = false;
        let p = RoutingPolicy::from_spec(&spec).unwrap();
        let b = p.rules.iter().find(|r| r.id == "postech-cidr").unwrap();
        assert_eq!(b.target.canonical(), "141.223.0.0/16");
        assert!(!b.enabled);
        // A custom rule cannot impersonate a built-in id.
        spec.rules.push(RuleSpec {
            id: "postech-domain".into(),
            origin: RuleOrigin::Custom,
            value: "*".into(),
            action: RuleAction::Vpn,
            enabled: true,
        });
        assert!(RoutingPolicy::from_spec(&spec).is_err());
    }

    #[test]
    fn detects_conflicts() {
        let p = policy(&[
            ("*.example.com", RuleAction::Vpn),
            ("*.example.com", RuleAction::Direct),
        ]);
        assert!(
            p.conflicts()
                .iter()
                .any(|c| c.kind == ConflictKind::Contradiction)
        );

        let p = policy(&[
            ("a.example.com", RuleAction::Vpn),
            ("*.example.com", RuleAction::Direct),
        ]);
        assert!(
            p.conflicts()
                .iter()
                .any(|c| c.kind == ConflictKind::Shadowed)
        );

        let p = policy(&[("141.223.0.0/16", RuleAction::Direct)]);
        assert!(
            p.conflicts()
                .iter()
                .any(|c| c.kind == ConflictKind::Contradiction && c.rule_id == "postech-cidr")
        );

        let p = policy(&[("10.0.0.0/8", RuleAction::Direct)]);
        assert!(
            p.conflicts()
                .iter()
                .any(|c| c.kind == ConflictKind::NoEffect)
        );

        let p = policy(&[
            ("141.223.10.0/24", RuleAction::Direct),
            ("example.postech.ac.kr", RuleAction::Direct),
        ]);
        assert!(p.conflicts().is_empty(), "{:?}", p.conflicts());
    }

    #[test]
    fn dns_domains_include_both_actions() {
        let p = policy(&[
            ("example.postech.ac.kr", RuleAction::Direct),
            ("*.example.com", RuleAction::Vpn),
        ]);
        let names: Vec<String> = p.dns_domains().iter().map(|d| d.to_string()).collect();
        assert_eq!(
            names,
            vec!["*.example.com", "*.postech.ac.kr", "example.postech.ac.kr"]
        );
        assert_eq!(
            p.match_domain("example.postech.ac.kr").unwrap().action,
            RuleAction::Direct
        );
        assert_eq!(
            p.match_domain("x.postech.ac.kr").unwrap().action,
            RuleAction::Vpn
        );
        assert!(p.match_domain("postech.ac.kr").is_none());
    }
}
