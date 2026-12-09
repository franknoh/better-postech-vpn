//! Route-set planning.
//!
//! The planner turns a [`RoutingPolicy`] plus runtime facts into the exact
//! set of prefixes that must be routed through the tunnel interface.
//! Exclusions are realized by set subtraction rather than by more-specific
//! routes through the physical gateway, so the plan never depends on the
//! current default gateway and survives network changes unchanged.
//!
//! Transport protection: the VPN server's own address is always subtracted
//! from the tunnel set. The official server (141.223.253.123 at the time of
//! writing) lies inside the default 141.223.0.0/16 rule, so without this the
//! tunnel would try to carry its own transport (a routing loop).

use std::net::IpAddr;

use ipnet::{IpNet, Ipv4Net, Ipv6Net};
use serde::{Deserialize, Serialize};

use crate::config::RoutingMode;
use crate::dynamic::LearnedAddress;
use crate::policy::RoutingPolicy;
use crate::rules::{RuleAction, RuleTarget};

#[derive(Debug, Clone, Default)]
pub struct PlanInput {
    /// Addresses of the VPN server; always use the underlying network.
    pub transport: Vec<IpAddr>,
    /// Local subnets and system DNS servers; always use the underlying network.
    pub protected: Vec<IpNet>,
    /// DNS servers provided by the VPN; reached through the tunnel.
    pub vpn_dns: Vec<IpAddr>,
    /// Prefixes the server asked to keep outside the tunnel.
    pub server_excludes: Vec<IpNet>,
    /// Addresses learned from DNS answers for domain rules.
    pub learned: Vec<LearnedAddress>,
    pub tunnel_v4: bool,
    pub tunnel_v6: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutePlan {
    /// Prefixes routed through the tunnel interface.
    pub tunnel: Vec<IpNet>,
    /// Prefixes that must not leak but cannot use the tunnel (blackholed).
    pub blocked: Vec<IpNet>,
    /// Prefixes the policy wants through the VPN but that cannot be routed.
    pub unrealizable: Vec<IpNet>,
}

impl RoutePlan {
    /// Whether `ip` is carried by the tunnel under this plan.
    pub fn routes_through_tunnel(&self, ip: IpAddr) -> bool {
        self.tunnel.iter().any(|n| n.contains(&ip))
    }

    pub fn is_blocked(&self, ip: IpAddr) -> bool {
        self.blocked.iter().any(|n| n.contains(&ip))
    }
}

fn host(ip: IpAddr) -> IpNet {
    IpNet::from(ip)
}

fn is_v4(n: &IpNet) -> bool {
    matches!(n, IpNet::V4(_))
}

/// `a` minus `b`, as a list of prefixes.
pub fn subtract(a: IpNet, b: &IpNet) -> Vec<IpNet> {
    if is_v4(&a) != is_v4(b) || !(a.contains(b) || b.contains(&a)) {
        return vec![a];
    }
    if b.contains(&a) {
        return Vec::new();
    }
    let Ok(halves) = a.subnets(a.prefix_len() + 1) else {
        return vec![a];
    };
    halves.flat_map(|h| subtract(h, b)).collect()
}

/// `includes` minus every prefix in `excludes`, aggregated.
pub fn subtract_all(includes: &[IpNet], excludes: &[IpNet]) -> Vec<IpNet> {
    let mut current = IpNet::aggregate(&includes.to_vec());
    for ex in excludes {
        current = current
            .into_iter()
            .flat_map(|inc| subtract(inc, ex))
            .collect();
    }
    IpNet::aggregate(&current)
}

pub fn plan_routes(policy: &RoutingPolicy, input: &PlanInput) -> RoutePlan {
    let transport: Vec<IpNet> = input.transport.iter().copied().map(host).collect();
    let mut always_direct = transport.clone();
    always_direct.extend(input.server_excludes.iter().copied());

    let desired = match policy.mode {
        RoutingMode::Full => {
            let all = vec![
                IpNet::V4(Ipv4Net::new(std::net::Ipv4Addr::UNSPECIFIED, 0).expect("valid")),
                IpNet::V6(Ipv6Net::new(std::net::Ipv6Addr::UNSPECIFIED, 0).expect("valid")),
            ];
            let mut excl = always_direct.clone();
            // Keep the local network reachable; system DNS goes through the VPN in full mode.
            excl.extend(
                input
                    .protected
                    .iter()
                    .filter(|n| n.prefix_len() < n.max_prefix_len())
                    .copied(),
            );
            subtract_all(&all, &excl)
        }
        RoutingMode::Split => {
            let mut include = Vec::new();
            let mut exclude = always_direct.clone();
            exclude.extend(input.protected.iter().copied());
            for r in policy.active_rules() {
                if let RuleTarget::Cidr(net) = r.target {
                    match r.action {
                        RuleAction::Vpn => include.push(net),
                        RuleAction::Direct => exclude.push(net),
                    }
                }
            }
            if policy.default_action == RuleAction::Vpn {
                include.push("0.0.0.0/0".parse().expect("valid"));
                include.push("::/0".parse().expect("valid"));
            }
            for l in &input.learned {
                match l.action {
                    RuleAction::Vpn => include.push(host(l.ip)),
                    RuleAction::Direct => exclude.push(host(l.ip)),
                }
            }
            let mut tunnel = subtract_all(&include, &exclude);
            // VPN DNS is VPN control traffic: reachable through the tunnel even
            // when a user exclusion covers it, but never the transport itself.
            let dns: Vec<IpNet> = input.vpn_dns.iter().copied().map(host).collect();
            tunnel.extend(subtract_all(&dns, &transport));
            IpNet::aggregate(&tunnel)
        }
    };

    let mut plan = RoutePlan::default();
    for net in desired {
        let available = if is_v4(&net) {
            input.tunnel_v4
        } else {
            input.tunnel_v6
        };
        if available {
            plan.tunnel.push(net);
        } else if policy.mode == RoutingMode::Full {
            // Without an address of this family on the tunnel, full-tunnel
            // traffic of that family would silently leak. Block it instead.
            plan.blocked.push(net);
        } else {
            plan.unrealizable.push(net);
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::dynamic::LearnedAddress;

    fn n(s: &str) -> IpNet {
        s.parse().unwrap()
    }
    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }
    const SERVER: &str = "141.223.253.123";

    fn input() -> PlanInput {
        PlanInput {
            transport: vec![ip(SERVER)],
            tunnel_v4: true,
            tunnel_v6: false,
            ..Default::default()
        }
    }

    #[test]
    fn subtract_splits_prefixes() {
        assert_eq!(
            subtract(n("10.0.0.0/8"), &n("192.168.0.0/16")),
            vec![n("10.0.0.0/8")]
        );
        assert!(subtract(n("10.1.0.0/16"), &n("10.0.0.0/8")).is_empty());
        let parts = subtract(n("10.0.0.0/30"), &n("10.0.0.1/32"));
        assert_eq!(parts, vec![n("10.0.0.0/32"), n("10.0.0.2/31")]);
        let parts = subtract_all(&[n("141.223.0.0/16")], &[n("141.223.10.0/24")]);
        assert_eq!(parts.len(), 8);
        assert!(!parts.iter().any(|p| p.contains(&ip("141.223.10.1"))));
        assert!(parts.iter().any(|p| p.contains(&ip("141.223.11.1"))));
    }

    #[test]
    fn default_split_plan_protects_the_vpn_server() {
        let policy = RoutingPolicy::from_config(&Config::default());
        let plan = plan_routes(&policy, &input());
        assert!(plan.routes_through_tunnel(ip("141.223.1.1")));
        assert!(
            !plan.routes_through_tunnel(ip(SERVER)),
            "transport must never enter the tunnel"
        );
        assert!(!plan.routes_through_tunnel(ip("8.8.8.8")));
        assert_eq!(plan.tunnel.len(), 16, "a /16 minus one host is 16 prefixes");
    }

    #[test]
    fn exclusions_are_subtracted_even_when_broader() {
        let mut cfg = Config::default();
        cfg.add_custom_rule("141.0.0.0/8", RuleAction::Direct)
            .unwrap();
        let plan = plan_routes(&RoutingPolicy::from_config(&cfg), &input());
        assert!(plan.tunnel.is_empty());
    }

    #[test]
    fn learned_addresses_are_added_and_subtracted() {
        let policy = RoutingPolicy::from_config(&Config::default());
        let mut inp = input();
        inp.learned = vec![
            LearnedAddress {
                ip: ip("203.0.113.7"),
                action: RuleAction::Vpn,
                names: vec!["a.example.com".into()],
                conflict: false,
            },
            LearnedAddress {
                ip: ip("141.223.5.5"),
                action: RuleAction::Direct,
                names: vec!["example.postech.ac.kr".into()],
                conflict: false,
            },
        ];
        let plan = plan_routes(&policy, &inp);
        assert!(plan.routes_through_tunnel(ip("203.0.113.7")));
        assert!(!plan.routes_through_tunnel(ip("141.223.5.5")));
        assert!(plan.routes_through_tunnel(ip("141.223.5.6")));
    }

    #[test]
    fn vpn_dns_and_protected_networks() {
        let mut cfg = Config::default();
        cfg.add_custom_rule("141.223.1.0/24", RuleAction::Direct)
            .unwrap();
        let mut inp = input();
        inp.vpn_dns = vec![ip("141.223.1.2")];
        inp.protected = vec![n("141.223.200.0/24"), n("192.168.0.0/24")];
        let plan = plan_routes(&RoutingPolicy::from_config(&cfg), &inp);
        assert!(
            plan.routes_through_tunnel(ip("141.223.1.2")),
            "VPN DNS stays reachable"
        );
        assert!(!plan.routes_through_tunnel(ip("141.223.1.3")));
        assert!(
            !plan.routes_through_tunnel(ip("141.223.200.9")),
            "local networks stay local"
        );
    }

    #[test]
    fn ipv6_rules_without_tunnel_ipv6_are_unrealizable() {
        let mut cfg = Config::default();
        cfg.add_custom_rule("2001:db8::/32", RuleAction::Vpn)
            .unwrap();
        let plan = plan_routes(&RoutingPolicy::from_config(&cfg), &input());
        assert_eq!(plan.unrealizable, vec![n("2001:db8::/32")]);
        let mut inp = input();
        inp.tunnel_v6 = true;
        let plan = plan_routes(&RoutingPolicy::from_config(&cfg), &inp);
        assert!(plan.routes_through_tunnel(ip("2001:db8::1")));
    }

    #[test]
    fn full_tunnel_routes_everything_but_transport_and_blocks_ipv6_leaks() {
        let mut cfg = Config::default();
        cfg.routing.mode = RoutingMode::Full;
        cfg.add_custom_rule("8.8.8.8", RuleAction::Direct).unwrap();
        let mut inp = input();
        inp.protected = vec![n("192.168.1.0/24"), n("192.168.1.1/32")];
        let plan = plan_routes(&RoutingPolicy::from_config(&cfg), &inp);
        assert!(
            plan.routes_through_tunnel(ip("8.8.8.8")),
            "rules are not applied in full mode"
        );
        assert!(plan.routes_through_tunnel(ip("1.1.1.1")));
        assert!(!plan.routes_through_tunnel(ip(SERVER)));
        assert!(!plan.routes_through_tunnel(ip("192.168.1.20")));
        assert!(plan.is_blocked(ip("2001:db8::1")));
    }

    #[test]
    fn server_excludes_are_honoured() {
        let mut inp = input();
        inp.server_excludes = vec![n("141.223.99.0/24")];
        let plan = plan_routes(&RoutingPolicy::from_config(&Config::default()), &inp);
        assert!(!plan.routes_through_tunnel(ip("141.223.99.1")));
    }
}
