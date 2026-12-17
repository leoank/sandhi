//! The config file (ADR-0005): the backends this machine is a member of, the names each
//! owns, and the local services each publishes inward. TOML, written by hand or by neusis.
//!
//! ```toml
//! [backends.leoank]
//! domains = ["tail1234.ts.net"]
//! forwards = [{ port = 22, to = "127.0.0.1:22" }, { port = 60001, to = "127.0.0.1:60001", protocol = "udp" }]
//!
//! [backends.leoank.tailnet]
//! hostname = "rogue"
//! authkey_file = "/run/agenix/leoankTsAuthKey"
//!
//! [backends.mesh.iroh]
//! key_file = "/run/agenix/sandhiMeshKey"
//! relay = "https://relay.example.net"
//! peers = { ghost001 = "2951a344…", rogue = "e58f21f4…" }
//! ```
//!
//! Top level, all optional: `state_dir`, `socket`, `dns`, where the DNS server listens, and
//! `[tun]`, the device the TUN front end runs on (none: no front end).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

/// The config file `sandhi up` runs from; [`crate::Builder::from_config`] makes a node of it.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Where each dutavas keeps its state, one directory per backend.
    pub state_dir: Option<PathBuf>,
    /// The control socket `sandhi connect` and `sandhi status` talk to.
    pub socket: Option<PathBuf>,
    /// Where the DNS server listens (UDP), for the resolver entries that send it each
    /// backend's domains; `127.0.0.1:53053` by default ([[EXP-20261128-rn6jge]]).
    pub dns: Option<SocketAddr>,
    /// The TUN front end's device; none: no TUN.
    pub tun: Option<TunConfig>,
    /// The backends by name.
    #[serde(default)]
    pub backends: BTreeMap<String, BackendConfig>,
    /// Who may talk to whom: the rules' base layer (ADR-0016, [`crate::rules`]).
    #[serde(default)]
    pub router: crate::rules::RouterConfig,
}

/// One backend in the config file: `[backends.<name>]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackendConfig {
    /// DNS domains this backend owns: `<peer>.<domain>` goes to it with the name unchanged.
    /// `<peer>.<backend name>` always does, with the backend's name taken off.
    #[serde(default)]
    pub domains: Vec<String>,
    /// Local services published into this backend.
    #[serde(default)]
    pub forwards: Vec<Forward>,
    /// The kind of network, one table per kind; exactly one is set.
    pub tailnet: Option<TailnetConfig>,
    /// An iroh backend's table.
    pub iroh: Option<IrohConfig>,
}

/// An iroh backend (ADR-0014): sandhi to sandhi, each machine an endpoint known by its id.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IrohConfig {
    /// This machine's secret key: 32 bytes, raw or as 64 hex characters (an agenix secret).
    pub key_file: PathBuf,
    /// The relay every member is homed on, and finds the others through.
    pub relay: String,
    /// The roster: each member's name and endpoint id (hex). Only these may call; this
    /// machine's own entry, when listed, is itself.
    #[serde(default)]
    pub peers: BTreeMap<String, String>,
}

/// A tailnet backend's table, `[backends.<name>.tailnet]`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TailnetConfig {
    /// The machine's name on the tailnet; this machine's hostname by default.
    pub hostname: Option<String>,
    /// The auth key, needed for the first join and after the tailnet logs the dutavas out.
    pub authkey_file: Option<PathBuf>,
    /// The tailnet removes the device soon after it goes offline: for tests.
    #[serde(default)]
    pub ephemeral: bool,
}

/// Where the TUN front end gets its device (ADR-0008); exactly one is set.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TunConfig {
    /// Linux: the TUN to open by name, made by neusis and owned by this user (`sandhi0`).
    pub device: Option<String>,
    /// darwin: the root helper's socket, which hands over a `utun` with its address and
    /// route; it lives as long as the daemon keeps it.
    pub helper: Option<PathBuf>,
}

/// A local service published into a backend: callers on the backend reaching this
/// machine's `port` are connected to `to`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Forward {
    /// The port callers reach on this machine's dutavas.
    pub port: u16,
    /// `host:port`, usually on loopback.
    pub to: String,
    /// TCP unless said otherwise.
    #[serde(default)]
    pub protocol: Protocol,
}

/// A forward's protocol.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    /// TCP: a stream per connection.
    #[default]
    Tcp,
    /// UDP: a flow per calling address.
    Udp,
}

impl std::fmt::Display for Protocol {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Protocol::Tcp => "tcp",
            Protocol::Udp => "udp",
        })
    }
}

/// The kind of a backend, with its settings.
#[derive(Debug, Clone)]
pub enum Kind {
    /// A tailnet.
    Tailnet(TailnetConfig),
    /// iroh.
    Iroh(IrohConfig),
}

impl Kind {
    /// The kind's name, as `sandhi backends` shows it and as its Cargo feature is named.
    pub fn label(&self) -> &'static str {
        match self {
            Kind::Tailnet(_) => "tailnet",
            Kind::Iroh(_) => "iroh",
        }
    }
}

impl BackendConfig {
    /// Its kind of network: exactly one table is set.
    pub fn kind(&self) -> Result<Kind> {
        match (&self.tailnet, &self.iroh) {
            (Some(t), None) => Ok(Kind::Tailnet(t.clone())),
            (None, Some(i)) => Ok(Kind::Iroh(i.clone())),
            (Some(_), Some(_)) => bail!("more than one kind of network: keep one of [tailnet] and [iroh]"),
            (None, None) => bail!("no kind of network given: add a [tailnet] or [iroh] table"),
        }
    }
}

impl Config {
    /// A config from its text, checked.
    pub fn parse(text: &str) -> Result<Config> {
        let config: Config = toml::from_str(text)?;
        config.validate()?;
        Ok(config)
    }

    /// Reads `path`; a missing file is an empty config, for `sandhi connect` on a machine
    /// whose daemon uses the default socket.
    pub fn load(path: &Path) -> Result<Config> {
        match std::fs::read_to_string(path) {
            Ok(text) => Config::parse(&text).with_context(|| format!("{}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    fn validate(&self) -> Result<()> {
        if let Some(t) = &self.tun
            && t.device.is_some() == t.helper.is_some()
        {
            bail!("[tun]: give either device (Linux) or helper (darwin)");
        }
        for (name, b) in &self.backends {
            b.kind().with_context(|| format!("backend {name}"))?;
        }
        check_backends(self.backends.iter().map(|(name, b)| (name.as_str(), b.domains.as_slice(), b.forwards.as_slice())))?;
        crate::router::Router::new(self)
            .check_forwards(self.backends.iter().map(|(name, b)| (name.as_str(), b.forwards.as_slice())))
    }

    /// The state directory: `$XDG_STATE_HOME/sandhi` by default.
    pub fn state_dir(&self) -> PathBuf {
        self.state_dir.clone().unwrap_or_else(|| xdg("XDG_STATE_HOME", ".local/state").join("sandhi"))
    }

    /// Where DNS is answered: `127.0.0.1:53053` by default.
    pub fn dns(&self) -> SocketAddr {
        self.dns.unwrap_or(SocketAddr::from(([127, 0, 0, 1], 53053)))
    }

    /// The control socket: `$XDG_RUNTIME_DIR/sandhi.sock`, else in the state directory.
    pub fn socket(&self) -> PathBuf {
        if let Some(s) = &self.socket {
            return s.clone();
        }
        match std::env::var_os("XDG_RUNTIME_DIR") {
            Some(d) if !d.is_empty() => PathBuf::from(d).join("sandhi.sock"),
            _ => self.state_dir().join("sandhi.sock"),
        }
    }
}

/// Each backend's name, the names it owns and its forwards hold together: a name is
/// lowercase letters, digits and dashes; a suffix belongs to one backend; a port is
/// forwarded once and to an address with a port. For a config file and a node built in code
/// alike (ADR-0015).
pub fn check_backends<'a>(backends: impl Iterator<Item = (&'a str, &'a [String], &'a [Forward])>) -> Result<()> {
    let mut owner: HashMap<String, &str> = HashMap::new();
    for (name, domains, forwards) in backends {
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
            bail!("backend {name:?}: a name is lowercase letters, digits and dashes");
        }
        // The backend's name is a one-label suffix of its own, and `<name>.internal` its
        // zone of sandhi's own names.
        let own = [name.to_string(), names_zone(name)];
        for suffix in own.into_iter().chain(domains.iter().map(|d| normalise(d))) {
            if suffix.is_empty() {
                bail!("backend {name}: an empty domain");
            }
            if let Some(other) = owner.insert(suffix.clone(), name) {
                bail!("{suffix} is owned by both {other} and {name}: a name belongs to one backend");
            }
        }
        let mut ports = HashSet::new();
        for f in forwards {
            if !ports.insert((f.port, f.protocol)) {
                bail!("backend {name}: {} port {} is forwarded twice", f.protocol, f.port);
            }
            if f.to.rsplit_once(':').and_then(|(_, p)| p.parse::<u16>().ok()).is_none() {
                bail!("backend {name}: forward to {:?} has no port", f.to);
            }
        }
    }
    Ok(())
}

/// The config file's default place.
pub fn default_path() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config").join("sandhi").join("config.toml")
}

fn xdg(var: &str, fallback: &str) -> PathBuf {
    match std::env::var_os(var) {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(fallback),
    }
}

/// The zone of sandhi's own names for a backend's peers: `<peer>.<backend>.internal`, a peer
/// by the first label of its name on the network (ADR-0012). `.internal` is reserved for
/// private use, so it never collides with a public name.
pub fn names_zone(backend: &str) -> String {
    format!("{backend}.internal")
}

/// A DNS name as the router compares it: lowercase, without leading or trailing dots.
pub fn normalise(name: &str) -> String {
    name.trim_matches('.').to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = r#"
        [backends.leoank]
        domains = ["Tail1234.ts.net."]
        forwards = [{ port = 22, to = "127.0.0.1:22" }]
        [backends.leoank.tailnet]
        hostname = "rogue"
        authkey_file = "/run/agenix/leoankTsAuthKey"

        [backends.runxi.tailnet]
    "#;

    #[test]
    fn a_config_names_backends_their_domains_and_forwards() {
        let c = Config::parse(EXAMPLE).unwrap();
        let leoank = &c.backends["leoank"];
        assert_eq!(leoank.forwards, vec![Forward { port: 22, to: "127.0.0.1:22".into(), protocol: Protocol::Tcp }]);
        assert!(matches!(leoank.kind().unwrap(), Kind::Tailnet(t) if t.hostname.as_deref() == Some("rogue")));
        assert!(c.backends["runxi"].domains.is_empty());
    }

    fn err(text: &str) -> String {
        format!("{:#}", Config::parse(text).unwrap_err())
    }

    #[test]
    fn a_name_owned_twice_is_refused() {
        let e = err(r#"
            [backends.a]
            domains = ["x.ts.net"]
            [backends.a.tailnet]
            [backends.b]
            domains = ["X.ts.net."]
            [backends.b.tailnet]
        "#);
        assert!(e.contains("x.ts.net is owned by both a and b"), "{e}");
        // a backend's name is one of its suffixes too
        let e = err(r#"
            [backends.a]
            domains = ["b"]
            [backends.a.tailnet]
            [backends.b.tailnet]
        "#);
        assert!(e.contains("owned by both"), "{e}");
        // and its zone of sandhi's own names
        let e = err(r#"
            [backends.a]
            domains = ["b.internal"]
            [backends.a.tailnet]
            [backends.b.tailnet]
        "#);
        assert!(e.contains("b.internal is owned by both"), "{e}");
    }

    #[test]
    fn an_iroh_backend_names_its_key_relay_and_roster_and_one_kind_only() {
        let c = Config::parse(
            r#"
            [backends.mesh.iroh]
            key_file = "/run/agenix/k"
            relay = "https://relay.example.net"
            peers = { ghost001 = "aa", rogue = "bb" }
        "#,
        )
        .unwrap();
        let Kind::Iroh(i) = c.backends["mesh"].kind().unwrap() else { panic!("not iroh") };
        assert_eq!(i.key_file, PathBuf::from("/run/agenix/k"));
        assert_eq!(i.peers.keys().collect::<Vec<_>>(), ["ghost001", "rogue"]);
        let e = err("[backends.a.tailnet]\n[backends.a.iroh]\nkey_file = \"k\"\nrelay = \"r\"");
        assert!(e.contains("more than one kind"), "{e}");
    }

    #[test]
    fn a_backend_needs_a_kind_and_sound_forwards() {
        assert!(err("[backends.a]\ndomains = []").contains("no kind of network"));
        assert!(err("[backends.a]\nforwards = [{ port = 22, to = \"localhost\" }]\n[backends.a.tailnet]").contains("has no port"));
        assert!(
            err("[backends.a]\nforwards = [{ port = 22, to = \"a:1\" }, { port = 22, to = \"a:2\" }]\n[backends.a.tailnet]")
                .contains("forwarded twice")
        );
        assert!(err("[backends.a]\nforwards = [{ port = 22, to = \"a:1\", protocol = \"sctp\" }]\n[backends.a.tailnet]").contains("unknown variant"));
        assert!(err("[backends.A.tailnet]").contains("lowercase"));
        assert!(err("[backends.a.tailnet]\nauthkey = \"x\"").contains("unknown field"));
    }

    #[test]
    fn a_port_is_forwarded_once_for_each_protocol() {
        let c = Config::parse(
            "[backends.a]\nforwards = [{ port = 60001, to = \"127.0.0.1:60001\" }, { port = 60001, to = \"127.0.0.1:60001\", protocol = \"udp\" }]\n[backends.a.tailnet]",
        )
        .unwrap();
        let p: Vec<Protocol> = c.backends["a"].forwards.iter().map(|f| f.protocol).collect();
        assert_eq!(p, [Protocol::Tcp, Protocol::Udp]);
        let e = err("[backends.a]\nforwards = [{ port = 1, to = \"a:1\", protocol = \"udp\" }, { port = 1, to = \"a:2\", protocol = \"udp\" }]\n[backends.a.tailnet]");
        assert!(e.contains("udp port 1 is forwarded twice"), "{e}");
    }

    #[test]
    fn the_tun_comes_from_one_place() {
        let c = Config::parse("[tun]\ndevice = \"sandhi0\"").unwrap();
        assert_eq!(c.tun.unwrap().device.as_deref(), Some("sandhi0"));
        assert!(Config::parse("[tun]\nhelper = \"/var/run/sandhi.sock\"").unwrap().tun.unwrap().helper.is_some());
        assert!(Config::parse("").unwrap().tun.is_none());
        assert!(err("[tun]").contains("either device"));
        assert!(err("[tun]\ndevice = \"sandhi0\"\nhelper = \"/s\"").contains("either device"));
    }
}
