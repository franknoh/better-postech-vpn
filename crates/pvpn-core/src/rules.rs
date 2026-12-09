//! Routing rules: parsing, normalization and matching of domains and CIDRs.

use std::fmt;
use std::net::IpAddr;
use std::str::FromStr;

use ipnet::IpNet;
use serde::{Deserialize, Serialize};

/// What happens to traffic that matches a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleAction {
    /// Route through the POSTECH VPN tunnel.
    Vpn,
    /// Use the ordinary (non-VPN) network.
    Direct,
}

impl fmt::Display for RuleAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            RuleAction::Vpn => "vpn",
            RuleAction::Direct => "direct",
        })
    }
}

impl FromStr for RuleAction {
    type Err = RuleError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "vpn" | "include" | "in" => Ok(RuleAction::Vpn),
            "direct" | "exclude" | "ex" => Ok(RuleAction::Direct),
            other => Err(RuleError::InvalidAction(other.to_string())),
        }
    }
}

/// The kind of value a rule matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleKind {
    Domain,
    Cidr,
}

impl fmt::Display for RuleKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            RuleKind::Domain => "domain",
            RuleKind::Cidr => "cidr",
        })
    }
}

/// Where a rule comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleOrigin {
    /// Defined in application code. Only the enabled flag can change.
    Builtin,
    /// Created by the user.
    Custom,
}

/// A validated domain pattern, stored in lowercase ASCII (punycode) form
/// without a trailing dot.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DomainPattern {
    /// Matches exactly this name.
    Exact(String),
    /// `*.suffix`: matches any name strictly below `suffix`, at any depth.
    /// Never matches `suffix` itself.
    Wildcard(String),
}

impl DomainPattern {
    /// Returns true when `name` (already normalized) matches.
    pub fn matches_normalized(&self, name: &str) -> bool {
        match self {
            DomainPattern::Exact(d) => name == d,
            DomainPattern::Wildcard(suffix) => is_strict_subdomain(name, suffix),
        }
    }

    /// Returns true when `name` (any case, optional trailing dot, IDN allowed) matches.
    pub fn matches(&self, name: &str) -> bool {
        match normalize_query_name(name) {
            Some(n) => self.matches_normalized(&n),
            None => false,
        }
    }

    /// The registrable part of the pattern (exact name or wildcard suffix).
    pub fn base(&self) -> &str {
        match self {
            DomainPattern::Exact(d) | DomainPattern::Wildcard(d) => d,
        }
    }

    /// True when every name matched by `other` is also matched by `self`.
    pub fn covers(&self, other: &DomainPattern) -> bool {
        match (self, other) {
            (DomainPattern::Exact(a), DomainPattern::Exact(b)) => a == b,
            (DomainPattern::Exact(_), DomainPattern::Wildcard(_)) => false,
            (DomainPattern::Wildcard(s), DomainPattern::Exact(b)) => is_strict_subdomain(b, s),
            (DomainPattern::Wildcard(s), DomainPattern::Wildcard(t)) => {
                s == t || is_strict_subdomain(t, s)
            }
        }
    }

    /// True when at least one name could match both patterns.
    pub fn overlaps(&self, other: &DomainPattern) -> bool {
        self.covers(other) || other.covers(self)
    }

    /// Specificity used to pick the most relevant matching rule for
    /// explanations: exact names beat wildcards, longer suffixes beat shorter.
    pub fn specificity(&self) -> u32 {
        match self {
            DomainPattern::Exact(d) => 10_000 + d.len() as u32,
            DomainPattern::Wildcard(s) => s.len() as u32,
        }
    }

    /// Human readable form with internationalized labels decoded.
    pub fn to_unicode(&self) -> String {
        let (unicode, _) = idna::domain_to_unicode(self.base());
        match self {
            DomainPattern::Exact(_) => unicode,
            DomainPattern::Wildcard(_) => format!("*.{unicode}"),
        }
    }
}

impl fmt::Display for DomainPattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DomainPattern::Exact(d) => f.write_str(d),
            DomainPattern::Wildcard(s) => write!(f, "*.{s}"),
        }
    }
}

/// Label-aware subdomain test: `name` is strictly below `suffix`.
fn is_strict_subdomain(name: &str, suffix: &str) -> bool {
    name.len() > suffix.len() + 1
        && name.ends_with(suffix)
        && name.as_bytes()[name.len() - suffix.len() - 1] == b'.'
}

/// The validated value of a rule.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RuleTarget {
    Domain(DomainPattern),
    Cidr(IpNet),
}

impl RuleTarget {
    /// Parses user input, inferring whether it is a domain or a CIDR.
    ///
    /// Accepts `example.com`, `*.example.com`, IDNs, `10.0.0.0/8`,
    /// `2001:db8::/32`, and bare IP addresses (converted to host prefixes).
    pub fn parse(input: &str) -> Result<Self, RuleError> {
        let s = input.trim();
        if s.is_empty() {
            return Err(RuleError::Empty);
        }
        if s.contains('/') || s.parse::<IpAddr>().is_ok() {
            return parse_cidr(s).map(RuleTarget::Cidr);
        }
        parse_domain_pattern(s).map(RuleTarget::Domain)
    }

    /// Parses input that must be of the given kind.
    pub fn parse_as(kind: RuleKind, input: &str) -> Result<Self, RuleError> {
        let target = Self::parse(input)?;
        if target.kind() != kind {
            return Err(RuleError::KindMismatch {
                expected: kind,
                found: target.kind(),
            });
        }
        Ok(target)
    }

    pub fn kind(&self) -> RuleKind {
        match self {
            RuleTarget::Domain(_) => RuleKind::Domain,
            RuleTarget::Cidr(_) => RuleKind::Cidr,
        }
    }

    /// Canonical string form, as stored in configuration.
    pub fn canonical(&self) -> String {
        self.to_string()
    }

    /// Human readable form (IDN decoded).
    pub fn display(&self) -> String {
        match self {
            RuleTarget::Domain(d) => d.to_unicode(),
            RuleTarget::Cidr(c) => c.to_string(),
        }
    }

    /// True when every destination matched by `other` is also matched by `self`.
    pub fn covers(&self, other: &RuleTarget) -> bool {
        match (self, other) {
            (RuleTarget::Domain(a), RuleTarget::Domain(b)) => a.covers(b),
            (RuleTarget::Cidr(a), RuleTarget::Cidr(b)) => a.contains(b),
            _ => false,
        }
    }

    /// True when the two targets can match a common destination. Domain and
    /// CIDR targets are only comparable once names are resolved.
    pub fn overlaps(&self, other: &RuleTarget) -> bool {
        match (self, other) {
            (RuleTarget::Domain(a), RuleTarget::Domain(b)) => a.overlaps(b),
            (RuleTarget::Cidr(a), RuleTarget::Cidr(b)) => a.contains(b) || b.contains(a),
            _ => false,
        }
    }
}

impl fmt::Display for RuleTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RuleTarget::Domain(d) => d.fmt(f),
            RuleTarget::Cidr(c) => c.fmt(f),
        }
    }
}

/// Errors produced while validating rule input.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RuleError {
    #[error("value is empty")]
    Empty,
    #[error("invalid CIDR: {0}")]
    InvalidCidr(String),
    #[error("invalid domain: {0}")]
    InvalidDomain(String),
    #[error("wildcards are only allowed as a leading \"*.\" label: {0}")]
    InvalidWildcard(String),
    #[error(
        "a leading dot is ambiguous; use \"*.{0}\" for subdomains or \"{0}\" for the exact name"
    )]
    LeadingDot(String),
    #[error("expected a {expected} rule but the value is a {found}")]
    KindMismatch { expected: RuleKind, found: RuleKind },
    #[error("invalid action: {0}")]
    InvalidAction(String),
    #[error("built-in rule \"{0}\" cannot be modified or deleted")]
    BuiltinImmutable(String),
    #[error("unknown rule: {0}")]
    UnknownRule(String),
    #[error("an identical rule already exists: {0}")]
    Duplicate(String),
}

fn parse_cidr(s: &str) -> Result<IpNet, RuleError> {
    let net = if let Ok(ip) = s.parse::<IpAddr>() {
        IpNet::from(ip)
    } else {
        let net: IpNet = s
            .parse()
            .map_err(|_| RuleError::InvalidCidr(s.to_string()))?;
        // Normalize host bits, e.g. 141.223.1.5/16 -> 141.223.0.0/16.
        net.trunc()
    };
    Ok(net)
}

/// Converts a query name to the canonical form used for matching.
/// Returns `None` for names that are not valid DNS names.
pub fn normalize_query_name(name: &str) -> Option<String> {
    let trimmed = name.trim();
    let trimmed = trimmed.strip_suffix('.').unwrap_or(trimmed);
    if trimmed.is_empty() {
        return None;
    }
    let ascii = if trimmed.is_ascii() {
        trimmed.to_ascii_lowercase()
    } else {
        idna::domain_to_ascii(trimmed).ok()?
    };
    if ascii.len() > 253 || ascii.split('.').any(|l| l.is_empty() || l.len() > 63) {
        return None;
    }
    Some(ascii)
}

fn parse_domain_pattern(input: &str) -> Result<DomainPattern, RuleError> {
    let mut s = input.trim().to_string();
    if s.ends_with('.') {
        s.pop();
    }
    if s.ends_with('.') {
        return Err(RuleError::InvalidDomain(input.to_string()));
    }
    if let Some(rest) = s.strip_prefix('.') {
        return Err(RuleError::LeadingDot(rest.to_string()));
    }
    let (wildcard, body) = match s.strip_prefix("*.") {
        Some(rest) => (true, rest.to_string()),
        None => (false, s.clone()),
    };
    if body.contains('*') || (!wildcard && s.contains('*')) {
        return Err(RuleError::InvalidWildcard(input.to_string()));
    }
    let ascii = if body.is_ascii() {
        body.to_ascii_lowercase()
    } else {
        idna::domain_to_ascii(&body).map_err(|_| RuleError::InvalidDomain(input.to_string()))?
    };
    validate_ascii_domain(&ascii).map_err(|_| RuleError::InvalidDomain(input.to_string()))?;
    Ok(if wildcard {
        DomainPattern::Wildcard(ascii)
    } else {
        DomainPattern::Exact(ascii)
    })
}

fn validate_ascii_domain(d: &str) -> Result<(), ()> {
    if d.is_empty() || d.len() > 253 {
        return Err(());
    }
    let labels: Vec<&str> = d.split('.').collect();
    for label in &labels {
        if label.is_empty() || label.len() > 63 {
            return Err(());
        }
        if label.starts_with('-') || label.ends_with('-') {
            return Err(());
        }
        if !label
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        {
            return Err(());
        }
    }
    // All-numeric names such as "141.223" look like partial IP addresses.
    if labels.iter().all(|l| l.bytes().all(|b| b.is_ascii_digit())) {
        return Err(());
    }
    Ok(())
}

/// A built-in rule. Definitions live in code; only the enabled state is persisted.
#[derive(Debug, Clone, Copy)]
pub struct BuiltinRule {
    pub id: &'static str,
    pub kind: RuleKind,
    pub value: &'static str,
    pub action: RuleAction,
}

impl BuiltinRule {
    pub fn target(&self) -> RuleTarget {
        RuleTarget::parse_as(self.kind, self.value).expect("built-in rules are valid")
    }
}

/// Built-in rules, in display order. Identifiers and values are immutable.
///
/// The apex `postech.ac.kr` is intentionally absent: `*.postech.ac.kr` only
/// matches subdomains. The apex can still be routed through the VPN when its
/// resolved address belongs to `141.223.0.0/16`.
pub const BUILTIN_RULES: [BuiltinRule; 2] = [
    BuiltinRule {
        id: "postech-cidr",
        kind: RuleKind::Cidr,
        value: "141.223.0.0/16",
        action: RuleAction::Vpn,
    },
    BuiltinRule {
        id: "postech-domain",
        kind: RuleKind::Domain,
        value: "*.postech.ac.kr",
        action: RuleAction::Vpn,
    },
];

pub fn builtin_rule(id: &str) -> Option<&'static BuiltinRule> {
    BUILTIN_RULES.iter().find(|r| r.id == id)
}

/// A fully resolved rule as used by the policy engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub id: String,
    pub origin: RuleOrigin,
    pub target: RuleTarget,
    pub action: RuleAction,
    pub enabled: bool,
}

impl Rule {
    pub fn matches_domain(&self, normalized_name: &str) -> bool {
        matches!(&self.target, RuleTarget::Domain(p) if p.matches_normalized(normalized_name))
    }

    pub fn matches_ip(&self, ip: IpAddr) -> bool {
        matches!(&self.target, RuleTarget::Cidr(net) if net.contains(&ip))
    }

    pub fn specificity(&self) -> u32 {
        match &self.target {
            RuleTarget::Domain(p) => p.specificity(),
            RuleTarget::Cidr(n) => u32::from(n.prefix_len()),
        }
    }
}

/// Creates a stable, human-friendly identifier for a new custom rule.
pub fn suggest_rule_id(target: &RuleTarget, existing: &[&str]) -> String {
    let raw = match target {
        RuleTarget::Domain(DomainPattern::Wildcard(s)) => format!("wildcard-{s}"),
        RuleTarget::Domain(DomainPattern::Exact(d)) => d.clone(),
        RuleTarget::Cidr(n) => n.to_string(),
    };
    let mut base: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    while base.contains("--") {
        base = base.replace("--", "-");
    }
    let base = base.trim_matches('-').to_string();
    let base = if base.is_empty() {
        "rule".to_string()
    } else {
        base
    };
    let taken = |id: &str| existing.contains(&id) || builtin_rule(id).is_some();
    if !taken(&base) {
        return base;
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|candidate| !taken(candidate))
        .expect("an unused identifier exists")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> DomainPattern {
        match RuleTarget::parse(s).unwrap() {
            RuleTarget::Domain(p) => p,
            other => panic!("expected domain, got {other:?}"),
        }
    }

    #[test]
    fn exact_domain_matches_only_itself() {
        let p = d("postech.ac.kr");
        assert!(p.matches("postech.ac.kr"));
        assert!(p.matches("POSTECH.AC.KR."));
        assert!(!p.matches("www.postech.ac.kr"));
        assert!(!p.matches("notpostech.ac.kr"));
    }

    #[test]
    fn wildcard_matches_subdomains_at_any_depth_but_not_apex() {
        let p = d("*.postech.ac.kr");
        assert!(p.matches("www.postech.ac.kr"));
        assert!(p.matches("a.b.c.postech.ac.kr"));
        assert!(p.matches("Library.Postech.AC.KR."));
        assert!(!p.matches("postech.ac.kr"));
        assert!(!p.matches("evilpostech.ac.kr"));
        assert!(!p.matches("postech.ac.kr.evil.com"));
        assert!(!p.matches("ac.kr"));
    }

    #[test]
    fn trailing_dot_and_case_are_normalized() {
        assert_eq!(d("Example.COM.").to_string(), "example.com");
        assert_eq!(d("*.Example.Com.").to_string(), "*.example.com");
    }

    #[test]
    fn idn_is_converted_to_punycode() {
        let p = d("*.포항공대.한국");
        let ascii = p.to_string();
        assert!(ascii.starts_with("*.xn--") && ascii.is_ascii(), "{ascii}");
        assert!(p.matches("www.포항공대.한국"));
        assert!(p.matches(&format!("www.{}", &ascii[2..])));
        assert!(!p.matches("포항공대.한국"));
        assert_eq!(p.to_unicode(), "*.포항공대.한국");
    }

    #[test]
    fn malformed_wildcards_are_rejected() {
        for bad in [
            "*",
            "*.",
            "**.example.com",
            "*example.com",
            "foo.*.com",
            "example.*",
            "*.*.com",
            "a*b.com",
        ] {
            assert!(RuleTarget::parse(bad).is_err(), "{bad} should be rejected");
        }
        assert!(matches!(
            RuleTarget::parse(".example.com"),
            Err(RuleError::LeadingDot(_))
        ));
    }

    #[test]
    fn malformed_domains_are_rejected() {
        for bad in [
            "exa mple.com",
            "a..b",
            "-a.com",
            "a-.com",
            "example..com.",
            "141.223",
            &format!("{}.com", "a".repeat(64)),
        ] {
            assert!(RuleTarget::parse(bad).is_err(), "{bad} should be rejected");
        }
    }

    #[test]
    fn cidrs_are_inferred_and_normalized() {
        assert_eq!(
            RuleTarget::parse("141.223.1.5/16").unwrap().to_string(),
            "141.223.0.0/16"
        );
        assert_eq!(
            RuleTarget::parse("10.1.2.3").unwrap().to_string(),
            "10.1.2.3/32"
        );
        assert_eq!(
            RuleTarget::parse("2001:DB8::1/32").unwrap().to_string(),
            "2001:db8::/32"
        );
        assert_eq!(
            RuleTarget::parse("2001:db8::1").unwrap().to_string(),
            "2001:db8::1/128"
        );
        assert!(RuleTarget::parse("10.0.0.0/33").is_err());
        assert!(RuleTarget::parse("10.0.0/8").is_err());
        assert_eq!(
            RuleTarget::parse("10.0.0.0/8").unwrap().kind(),
            RuleKind::Cidr
        );
        assert_eq!(
            RuleTarget::parse("example.com").unwrap().kind(),
            RuleKind::Domain
        );
    }

    #[test]
    fn parse_as_checks_kind() {
        assert!(RuleTarget::parse_as(RuleKind::Cidr, "example.com").is_err());
        assert!(RuleTarget::parse_as(RuleKind::Domain, "example.com").is_ok());
    }

    #[test]
    fn coverage_and_overlap() {
        assert!(d("*.example.com").covers(&d("a.example.com")));
        assert!(d("*.example.com").covers(&d("*.a.example.com")));
        assert!(!d("*.example.com").covers(&d("example.com")));
        assert!(!d("a.example.com").covers(&d("*.example.com")));
        assert!(d("a.example.com").overlaps(&d("*.example.com")));
        assert!(!d("example.com").overlaps(&d("*.example.com")));
        let a = RuleTarget::parse("141.223.0.0/16").unwrap();
        let b = RuleTarget::parse("141.223.10.0/24").unwrap();
        assert!(a.covers(&b) && !b.covers(&a) && a.overlaps(&b));
    }

    #[test]
    fn builtin_rules_are_valid() {
        for r in BUILTIN_RULES {
            let t = r.target();
            assert_eq!(t.canonical(), r.value);
        }
        assert!(builtin_rule("postech-cidr").is_some());
        assert!(BUILTIN_RULES.iter().all(|r| r.value != "postech.ac.kr"));
    }

    #[test]
    fn rule_ids_are_stable_and_unique() {
        let t = RuleTarget::parse("*.example.com").unwrap();
        assert_eq!(suggest_rule_id(&t, &[]), "wildcard-example-com");
        assert_eq!(
            suggest_rule_id(&t, &["wildcard-example-com"]),
            "wildcard-example-com-2"
        );
        let c = RuleTarget::parse("141.223.10.0/24").unwrap();
        assert_eq!(suggest_rule_id(&c, &[]), "141-223-10-0-24");
    }
}
