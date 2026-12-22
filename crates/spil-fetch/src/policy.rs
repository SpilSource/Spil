use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use ipnet::IpNet;
use serde::{Deserialize, Serialize};
use url::{Host, Url};

use crate::ErrorKind;

/// Administrator settings, independent of the asset repository. Host names
/// use the canonical spelling from `AssetUrl::host()` (including IPv6 brackets).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Policy {
    pub allow_https_public: bool,
    pub approved_hosts: Vec<String>,
    pub allow_lan_hosts: Vec<LanHost>,
    pub max_redirects: u8,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            allow_https_public: true,
            approved_hosts: Vec::new(),
            allow_lan_hosts: Vec::new(),
            max_redirects: 3,
        }
    }
}

/// A LAN host is restricted to its listed endpoints, even if DNS later returns a public IP.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanHost {
    pub host: String,
    pub scheme: Scheme,
    pub port: u16,
    pub cidr: IpNet,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate_sha256: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scheme {
    Http,
    Https,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Target {
    Public,
    Lan(IpNet, Option<String>),
}

const LAN: [IpNet; 5] = [
    IpNet::new_assert(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 0)), 8),
    IpNet::new_assert(IpAddr::V4(Ipv4Addr::new(100, 64, 0, 0)), 10),
    IpNet::new_assert(IpAddr::V4(Ipv4Addr::new(172, 16, 0, 0)), 12),
    IpNet::new_assert(IpAddr::V4(Ipv4Addr::new(192, 168, 0, 0)), 16),
    IpNet::new_assert(IpAddr::V6(Ipv6Addr::new(0xfc00, 0, 0, 0, 0, 0, 0, 0)), 7),
];

fn valid_host(host: &str) -> bool {
    let Ok(parsed) = Host::parse(host) else {
        return false;
    };
    if parsed.to_string() != host {
        return false;
    }
    !matches!(parsed, Host::Domain(_))
        || (host.len() <= 253
            && host.split('.').all(|label| {
                (1..=63).contains(&label.len())
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            }))
}

impl Policy {
    pub(super) fn validate(&self) -> Result<(), ErrorKind> {
        if self.max_redirects > 3 || !self.approved_hosts.iter().all(|host| valid_host(host)) {
            return Err(ErrorKind::InvalidPolicy);
        }
        let mut endpoints = HashSet::new();
        for rule in &self.allow_lan_hosts {
            if !self.approved_hosts.contains(&rule.host)
                || rule.certificate_sha256.as_ref().is_some_and(|pin| {
                    rule.scheme != Scheme::Https || spil_pki::client_config(pin, None).is_err()
                })
                || rule.port == 0
                || !endpoints.insert((&rule.host, rule.port, rule.scheme))
                || rule.cidr.trunc() != rule.cidr
                || !LAN.iter().any(|net| net.contains(&rule.cidr))
            {
                return Err(ErrorKind::InvalidPolicy);
            }
        }
        Ok(())
    }

    pub(super) fn target(&self, url: &Url) -> Result<Target, ErrorKind> {
        let host = url.host_str().ok_or(ErrorKind::Forbidden)?;
        if !self.approved_hosts.iter().any(|name| name == host) {
            return Err(ErrorKind::Unapproved(host.into()));
        }
        let port = url.port_or_known_default().ok_or(ErrorKind::Forbidden)?;
        if port == 0 || host == "localhost" || host.ends_with(".localhost") {
            return Err(ErrorKind::Forbidden);
        }
        let scheme = match url.scheme() {
            "http" => Scheme::Http,
            "https" => Scheme::Https,
            _ => return Err(ErrorKind::Forbidden),
        };
        let mut lan = false;
        for rule in self.allow_lan_hosts.iter().filter(|rule| rule.host == host) {
            lan = true;
            if rule.port == port && rule.scheme == scheme {
                return Ok(Target::Lan(rule.cidr, rule.certificate_sha256.clone()));
            }
        }
        if lan
            || scheme != Scheme::Https
            || !self.allow_https_public
            || url.domain().is_some_and(|name| {
                !name.contains('.')
                    || [".local", ".lan", ".internal", ".home.arpa"]
                        .iter()
                        .any(|suffix| name.ends_with(suffix))
            })
        {
            return Err(ErrorKind::Forbidden);
        }
        Ok(Target::Public)
    }
}

impl Target {
    pub(super) fn certificate_pin(&self) -> Option<&str> {
        match self {
            Self::Public => None,
            Self::Lan(_, pin) => pin.as_deref(),
        }
    }

    pub(super) fn check(
        &self,
        addrs: &[SocketAddr],
        own: &HashSet<IpAddr>,
    ) -> Result<(), ErrorKind> {
        if addrs.is_empty() {
            return Err(ErrorKind::Dns);
        }
        for addr in addrs {
            let ip = addr.ip().to_canonical();
            if own.contains(&ip) || !self.allows(ip) {
                return Err(ErrorKind::Blocked(addr.ip()));
            }
        }
        Ok(())
    }

    fn allows(&self, ip: IpAddr) -> bool {
        // Metadata and platform services that live outside link-local ranges.
        if ip == Ipv4Addr::new(168, 63, 129, 16)
            || ip == Ipv4Addr::new(100, 100, 100, 200)
            || ip == Ipv6Addr::new(0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254)
        {
            return false;
        }
        if let Self::Lan(net, _) = self {
            let broadcast = ip.is_ipv4() && net.prefix_len() < 31 && net.broadcast() == ip;
            return net.contains(&ip) && !broadcast;
        }
        if LAN.iter().any(|net| net.contains(&ip)) {
            return false;
        }
        // Fail closed on special-use space, including transition prefixes that
        // could tunnel a forbidden IPv4 destination behind a routable IPv6 IP.
        match ip {
            IpAddr::V4(v4) => !matches!(
                v4.octets(),
                [0 | 127 | 224..=255, ..]
                    | [169, 254, ..]
                    | [192, 0, 0 | 2, _]
                    | [192, 88, 99, _]
                    | [198, 18 | 19, ..]
                    | [198, 51, 100, _]
                    | [203, 0, 113, _]
            ),
            IpAddr::V6(v6) => {
                let [a, b, ..] = v6.segments();
                (0x2000..=0x3fff).contains(&a)
                    && !matches!(
                        (a, b),
                        (0x2001, 0..=0x1ff | 0xdb8) | (0x2002, _) | (0x3fff, 0..=0xfff)
                    )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn policy() -> Policy {
        Policy {
            allow_https_public: true,
            approved_hosts: ["cdn.example", "ha.local", "media.example"]
                .map(String::from)
                .into(),
            allow_lan_hosts: vec![
                LanHost {
                    host: "ha.local".into(),
                    scheme: Scheme::Http,
                    port: 8123,
                    cidr: "192.168.1.0/24".parse().unwrap(),
                    certificate_sha256: None,
                },
                LanHost {
                    host: "media.example".into(),
                    scheme: Scheme::Https,
                    port: 443,
                    cidr: "fd00::/8".parse().unwrap(),
                    certificate_sha256: None,
                },
            ],
            max_redirects: 3,
        }
    }

    #[test]
    fn optional_leaf_pin_is_restricted_to_https_lan_rules() {
        let mut settings = serde_json::to_value(policy()).unwrap();
        let valid = |v: &serde_json::Value| {
            serde_json::from_value::<Policy>(v.clone()).is_ok_and(|p| p.validate().is_ok())
        };
        settings["allow_lan_hosts"][1]["certificate_sha256"] = json!("ab".repeat(32));
        assert!(valid(&settings));
        settings["allow_lan_hosts"][0]["certificate_sha256"] = json!("ab".repeat(32));
        assert!(!valid(&settings));
        settings["allow_lan_hosts"][0]["certificate_sha256"] = json!(null);
        settings["allow_lan_hosts"][1]["certificate_sha256"] = json!("bad-pin");
        assert!(!valid(&settings));
    }

    #[test]
    fn serde_defaults_and_strict_settings() {
        let p: Policy = serde_json::from_value(json!({"approved_hosts":["cdn.example"]})).unwrap();
        assert!(p.allow_https_public);
        assert_eq!(p.max_redirects, 3);
        assert!(p.allow_lan_hosts.is_empty());
        let config = serde_json::to_value(policy()).unwrap();
        assert_eq!(config["allow_lan_hosts"][0]["scheme"], "http");
        assert!(
            serde_json::from_value::<Policy>(config.clone())
                .unwrap()
                .validate()
                .is_ok()
        );
        for field in ["/allow_lan_hosts/0", ""] {
            let mut bad = config.clone();
            bad.pointer_mut(field).unwrap()["typo"] = json!(true);
            assert!(serde_json::from_value::<Policy>(bad).is_err());
        }
    }

    #[test]
    fn malformed_or_ambiguous_permissions_are_rejected() {
        assert!(policy().validate().is_ok());
        assert!(
            Policy {
                max_redirects: 4,
                ..policy()
            }
            .validate()
            .is_err()
        );
        for host in [
            "",
            "*.example",
            "cdn.example:80",
            "a@b",
            "cdn.example.",
            "foo/bar",
            "127.1",
        ] {
            let mut p = policy();
            p.approved_hosts.push(host.into());
            assert!(p.validate().is_err(), "{host}");
        }
        for range in [
            "0.0.0.0/0",
            "::/0",
            "192.168.1.4/24",
            "10.0.0.0/7",
            "8.8.8.8/32",
        ] {
            let mut p = policy();
            p.allow_lan_hosts[0].cidr = range.parse().unwrap();
            assert!(p.validate().is_err(), "{range}");
        }
        let mut p = policy();
        p.allow_lan_hosts.push(p.allow_lan_hosts[0].clone());
        assert!(p.validate().is_err());
        let mut p = policy();
        p.allow_lan_hosts[0].port = 0;
        assert!(p.validate().is_err());
    }

    #[test]
    fn approval_precedes_dns_and_lan_is_exact() {
        let mut p = policy();
        let cdn = Url::parse("https://cdn.example:8443/image").unwrap();
        assert_eq!(
            Policy::default().target(&cdn),
            Err(ErrorKind::Unapproved("cdn.example".into()))
        );
        assert_eq!(p.target(&cdn), Ok(Target::Public));
        assert_eq!(
            p.target(&Url::parse("http://ha.local:8123/").unwrap()),
            Ok(Target::Lan(p.allow_lan_hosts[0].cidr, None))
        );
        assert_eq!(
            p.target(&Url::parse("https://media.example/").unwrap()),
            Ok(Target::Lan(p.allow_lan_hosts[1].cidr, None))
        );
        for url in [
            "http://cdn.example/",
            "https://cdn.example:0/",
            "https://x.cdn.example/",
            "https://cdn.example.evil/",
            "https://cdn.example./",
            "https://ha.local:8123/",
            "http://ha.local:8124/",
            "https://media.example:8443/",
        ] {
            assert!(p.target(&Url::parse(url).unwrap()).is_err(), "{url}");
        }
        p.allow_https_public = false;
        assert!(p.target(&cdn).is_err());
        p.approved_hosts.clear();
        assert!(matches!(
            p.target(&Url::parse("http://ha.local:8123/").unwrap()),
            Err(ErrorKind::Unapproved(_))
        ));
        for host in [
            "localhost",
            "box.localhost",
            "box.local",
            "box.lan",
            "box.home.arpa",
            "box.internal",
            "singlelabel",
        ] {
            let p = Policy {
                approved_hosts: vec![host.into()],
                ..policy()
            };
            assert!(
                p.target(&Url::parse(&format!("https://{host}/")).unwrap())
                    .is_err()
            );
        }
    }

    fn addr(ip: &str) -> SocketAddr {
        SocketAddr::new(ip.parse().unwrap(), 443)
    }

    #[test]
    fn check_every_answer_even_mapped_and_own_addresses() {
        let own = HashSet::from([addr("8.8.4.4").ip(), addr("192.168.1.9").ip()]);
        let public = [addr("8.8.8.8"), addr("2606:4700:4700::1111")];
        assert_eq!(Target::Public.check(&public, &own), Ok(()));
        assert_eq!(Target::Public.check(&[], &own), Err(ErrorKind::Dns));
        for ip in [
            "0.1.2.3",
            "10.4.5.6",
            "100.64.0.1",
            "127.99.0.1",
            "169.254.169.254",
            "168.63.129.16",
            "172.20.1.1",
            "192.0.0.1",
            "192.0.2.1",
            "192.88.99.1",
            "192.168.1.2",
            "198.18.0.1",
            "198.51.100.1",
            "203.0.113.1",
            "224.1.1.1",
            "240.1.2.3",
            "255.255.255.255",
            "8.8.4.4",
            "::",
            "::1",
            "::ffff:8.8.4.4",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
            "::127.0.0.1",
            "64:ff9b::7f00:1",
            "100::1",
            "2001::1",
            "2001:2::1",
            "2001:db8::1",
            "2002:7f00:1::1",
            "3fff::1",
            "fd00::1",
            "fe80::1",
            "fec0::1",
            "ff02::1",
        ] {
            let bad = addr(ip);
            assert_eq!(
                Target::Public.check(&[public[0], bad, public[1]], &own),
                Err(ErrorKind::Blocked(bad.ip())),
                "{ip}"
            );
        }
    }

    #[test]
    fn lan_cannot_escape_pin_or_reach_metadata_broadcast_or_hub() {
        for (net, good, bad) in [
            (
                "192.168.1.0/24",
                "192.168.1.2",
                &[
                    "192.168.2.1",
                    "192.168.1.9",
                    "192.168.1.255",
                    "::ffff:192.168.1.9",
                ][..],
            ),
            ("100.64.0.0/10", "100.64.0.4", &["100.100.100.200"]),
            ("fc00::/7", "fd00::1", &["fd00:ec2::254"]),
        ] {
            let target = Target::Lan(net.parse().unwrap(), None);
            let own = HashSet::from([addr("192.168.1.9").ip()]);
            assert_eq!(target.check(&[addr(good)], &own), Ok(()));
            for ip in bad
                .iter()
                .chain(["127.0.0.1", "169.254.169.254", "8.8.8.8", "::1"].iter())
            {
                assert_eq!(
                    target.check(&[addr(good), addr(ip)], &own),
                    Err(ErrorKind::Blocked(addr(ip).ip())),
                    "{ip}"
                );
            }
        }
    }
}
