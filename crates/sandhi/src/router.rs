//! Which backend a name belongs to (ADR-0001): the longest suffix that matches, owned by one
//! backend only (the config refuses a suffix owned twice), and no fallback to another. A
//! backend owns its domains, its name (`<peer>.<backend>`, for `connect`) and its zone of
//! sandhi's own names (`<peer>.<backend>.internal`, ADR-0012).

use crate::config::{Config, names_zone, normalise};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    /// The backend that owns the name.
    pub backend: String,
    /// The name to dial on that backend.
    pub host: String,
    /// The suffix that matched: one of the backend's domains, or its name or its
    /// `.internal` zone for an alias.
    pub zone: String,
    /// The suffix was an alias: `host` is the peer's name without the network's domain.
    pub alias: bool,
}

#[derive(Debug, Clone)]
struct Suffix {
    suffix: String,
    backend: String,
    /// `<peer>.<backend name>`: the backend's name is taken off before dialling.
    alias: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Router {
    /// Longest first.
    suffixes: Vec<Suffix>,
    /// Each backend's domains, in the config's order.
    domains: std::collections::BTreeMap<String, Vec<String>>,
}

impl Router {
    pub fn new(config: &Config) -> Router {
        Router::from_backends(config.backends.iter().map(|(name, b)| (name.as_str(), b.domains.as_slice())))
    }

    /// From each backend's name and domains, checked already ([`crate::config::check_backends`]).
    pub fn from_backends<'a>(backends: impl Iterator<Item = (&'a str, &'a [String])>) -> Router {
        let mut suffixes = Vec::new();
        let mut domains = std::collections::BTreeMap::new();
        for (name, backend_domains) in backends {
            let name = name.to_string();
            suffixes.push(Suffix { suffix: name.clone(), backend: name.clone(), alias: true });
            suffixes.push(Suffix { suffix: names_zone(&name), backend: name.clone(), alias: true });
            for d in backend_domains {
                suffixes.push(Suffix { suffix: normalise(d), backend: name.clone(), alias: false });
            }
            domains.insert(name, backend_domains.iter().map(|d| normalise(d)).collect());
        }
        suffixes.sort_by_key(|s| std::cmp::Reverse(s.suffix.len()));
        Router { suffixes, domains }
    }

    /// A backend's domains, in the config's order.
    pub fn domains(&self, backend: &str) -> &[String] {
        self.domains.get(backend).map(Vec::as_slice).unwrap_or_default()
    }

    /// The names a route's peer is looked for by on its backend: the full name, or for an
    /// alias of one label that label, which names the peer whose name starts with it
    /// ([`crate::peers::names`]), whether or not the backend's domains are configured. An
    /// alias of more labels names no peer.
    pub fn full_names(&self, route: &Route) -> Vec<String> {
        if route.alias && route.host.contains('.') {
            return Vec::new();
        }
        vec![route.host.clone()]
    }

    /// A forward's target on a backend, when its `to` (`host:port`) is a name one owns: the
    /// forward then bridges two backends (ADR-0016's across), not a local service.
    pub fn across_target(&self, to: &str) -> Option<(Route, u16)> {
        let (host, port) = to.rsplit_once(':')?;
        Some((self.route(host)?, port.parse().ok()?))
    }

    /// Each forward that bridges backends points at another backend than its own.
    pub fn check_forwards<'a>(&self, backends: impl Iterator<Item = (&'a str, &'a [crate::config::Forward])>) -> anyhow::Result<()> {
        for (name, forwards) in backends {
            for f in forwards {
                if let Some((route, _)) = self.across_target(&f.to)
                    && route.backend == name
                {
                    anyhow::bail!("backend {name}: forward to {} points back into {name}", f.to);
                }
            }
        }
        Ok(())
    }

    pub fn route(&self, host: &str) -> Option<Route> {
        let host = normalise(host);
        self.suffixes.iter().find_map(|s| {
            let peer = host.strip_suffix(&s.suffix)?.strip_suffix('.')?;
            if peer.is_empty() {
                return None;
            }
            Some(Route {
                backend: s.backend.clone(),
                host: if s.alias { peer.to_string() } else { host.clone() },
                zone: s.suffix.clone(),
                alias: s.alias,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn router() -> Router {
        Router::new(
            &Config::parse(
                r#"
                [backends.leoank]
                domains = ["tail1234.ts.net"]
                [backends.leoank.tailnet]
                [backends.runxi]
                domains = ["tail9999.ts.net"]
                [backends.runxi.tailnet]
                [backends.wide]
                domains = ["ts.net"]
                [backends.wide.tailnet]
            "#,
            )
            .unwrap(),
        )
    }

    fn route(host: &str) -> Option<(String, String)> {
        router().route(host).map(|r| (r.backend, r.host))
    }

    fn some(backend: &str, host: &str) -> Option<(String, String)> {
        Some((backend.into(), host.into()))
    }

    #[test]
    fn a_domain_routes_the_whole_name_to_its_owner() {
        assert_eq!(route("ghost001.tail1234.ts.net"), some("leoank", "ghost001.tail1234.ts.net"));
        assert_eq!(route("GHOST001.Tail1234.ts.net."), some("leoank", "ghost001.tail1234.ts.net"));
        assert_eq!(route("ghost001.tail9999.ts.net"), some("runxi", "ghost001.tail9999.ts.net"));
    }

    #[test]
    fn a_backend_name_routes_the_peer_alone() {
        assert_eq!(route("ghost001.leoank"), some("leoank", "ghost001"));
        assert_eq!(route("ghost001.runxi"), some("runxi", "ghost001"));
        assert_eq!(router().route("ghost001.runxi").unwrap().zone, "runxi");
        assert_eq!(router().route("a.b.tail9999.ts.net").unwrap().zone, "tail9999.ts.net");
    }

    #[test]
    fn a_backends_internal_zone_routes_the_peer_alone() {
        assert_eq!(route("ghost001.leoank.internal"), some("leoank", "ghost001"));
        assert_eq!(route("Ghost001.LEOANK.internal."), some("leoank", "ghost001"));
        let r = router().route("ghost001.runxi.internal").unwrap();
        assert_eq!((r.zone.as_str(), r.alias), ("runxi.internal", true));
        assert_eq!(route("leoank.internal"), None);
        assert_eq!(route("ghost001.other.internal"), None);
    }

    #[test]
    fn an_alias_of_one_label_is_that_label() {
        let r = router();
        let names = |h: &str| r.full_names(&r.route(h).unwrap());
        assert_eq!(names("ghost001.leoank.internal"), ["ghost001"]);
        assert_eq!(names("ghost001.leoank"), ["ghost001"]);
        assert_eq!(names("ghost001.tail1234.ts.net"), ["ghost001.tail1234.ts.net"]);
        assert!(names("a.ghost001.leoank.internal").is_empty());
    }

    #[test]
    fn the_longest_suffix_wins_and_nothing_falls_back() {
        assert_eq!(route("x.tail1234.ts.net"), some("leoank", "x.tail1234.ts.net"));
        assert_eq!(route("x.other.ts.net"), some("wide", "x.other.ts.net"));
        assert_eq!(route("example.com"), None);
        assert_eq!(route("leoank"), None);
        // a domain's own apex is not a peer of it, but is a name under a shorter domain
        assert_eq!(route("tail1234.ts.net"), some("wide", "tail1234.ts.net"));
        assert_eq!(route("ts.net"), None);
        assert_eq!(route("xleoank"), None);
    }
}
