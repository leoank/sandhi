//! Who may talk to whom (ADR-0016): every flow, in, out or across, is decided by the rules,
//! locally and once per flow, and refused unless a rule allows it. The rules are a base (the
//! config file's `[router]`, later sandhi-hub's bundle) and a local layer of refusals in the
//! state directory, set at runtime and kept across restarts. Each change is checked whole,
//! then swapped in at once: a decision in flight never waits on it.
//!
//! Machines are named by their identities on each backend (`tailnet:<backend>:<stable node
//! ID>`, `iroh:<endpoint id>`), never by network names ([[EXP-20261216-h8y765]]).
//!
//! ```toml
//! [router]
//! mode = "audit"                       # or "enforce"
//! policies = ["/etc/sandhi/fleet.cedar"] # with the `policy` feature
//!
//! [router.machines.karkinos]
//! ids = ["tailnet:leoank:nXyZ123CNTRL", "iroh:86e01eed…"]
//! tags = ["lab"]
//!
//! [router.tags]
//! lab = ["fleet"]                      # a tag in other tags
//!
//! [[router.allow]]
//! direction = "in"
//! backend = "leoank"
//! from = ["tag:fleet"]
//! ports = ["22", "60001-60010"]
//! ```

#[cfg(feature = "policy")]
mod cedar;
mod list;

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use arc_swap::ArcSwap;
use serde::{Deserialize, Serialize};

use crate::config::Protocol;

/// Whether refusals are enforced or only counted and logged (ADR-0016: each machine audits
/// before it enforces).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Decided, logged and counted; nothing refused.
    #[default]
    Audit,
    /// Refused flows are refused.
    Enforce,
}

/// The config file's `[router]`: the base layer.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouterConfig {
    /// Audit or enforce; audit by default.
    #[serde(default)]
    pub mode: Mode,
    /// This machine's name among `machines`, which makes the local user one of its members.
    pub this: Option<String>,
    /// Machines by name: their identities on each backend and sandhi's tags.
    #[serde(default)]
    pub machines: BTreeMap<String, Machine>,
    /// Tags within other tags: `lab = ["fleet"]`.
    #[serde(default)]
    pub tags: BTreeMap<String, Vec<String>>,
    /// Flows allowed, in a form that needs no policy language.
    #[serde(default)]
    pub allow: Vec<Entry>,
    /// Cedar policy files (the `policy` feature).
    #[serde(default)]
    pub policies: Vec<PathBuf>,
}

/// A machine as the rules know it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Machine {
    /// Its identity on each backend: `tailnet:<backend>:<stable node ID>`, `iroh:<endpoint id>`.
    #[serde(default)]
    pub ids: Vec<String>,
    /// sandhi's tags for it.
    #[serde(default)]
    pub tags: Vec<String>,
}

/// Which way a flow goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    /// A peer to this machine's port.
    In,
    /// This machine's user to a peer.
    Out,
    /// A peer on one backend to a peer on another, through a forward here.
    Across,
}

/// One allowed (in `allow`) or refused (in the local layer) kind of flow. Every field left
/// out matches anything.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// In, out or across.
    pub direction: Option<Direction>,
    /// The backend (in, out), or the caller's (across).
    pub backend: Option<String>,
    /// The other backend, for across: the target's.
    pub to_backend: Option<String>,
    /// Who starts it: callers (in, across) or local users (out, `user:<name>`).
    #[serde(default)]
    pub from: Vec<String>,
    /// Who it reaches: peers (out, across).
    #[serde(default)]
    pub to: Vec<String>,
    /// Ports, `"22"` or `"60001-60010"`.
    #[serde(default)]
    pub ports: Vec<String>,
    /// TCP or UDP; either when left out.
    pub protocol: Option<Protocol>,
}

/// A flow to decide. Identities are as the rules name them (`tailnet:leoank:n…CNTRL`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Flow {
    /// A peer to this machine's port.
    In {
        /// The backend it came in on.
        backend: String,
        /// The caller's identity.
        caller: String,
        /// This machine's port.
        port: u16,
        /// TCP or UDP.
        protocol: Protocol,
    },
    /// The local user to a peer.
    Out {
        /// The backend it goes out on.
        backend: String,
        /// The local user.
        user: String,
        /// The peer's identity.
        peer: String,
        /// The peer's port.
        port: u16,
        /// TCP or UDP.
        protocol: Protocol,
    },
    /// A peer on one backend to a peer on another, through a forward here.
    Across {
        /// The caller's backend.
        from: String,
        /// The target's backend.
        to: String,
        /// The caller's identity.
        caller: String,
        /// The target's identity.
        target: String,
        /// The target's port.
        port: u16,
        /// TCP or UDP.
        protocol: Protocol,
    },
}

/// A decision: allowed or not, and by which rule (`default` when none matched).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// Whether the rules allow the flow.
    pub allowed: bool,
    /// The rules that decided it: `allow#3`, `deny#1`, `<policy file>#2`, or `default`.
    pub by: Vec<String>,
    /// Whether a refusal is enforced (else only counted and logged).
    pub enforced: bool,
}

impl Verdict {
    /// Whether the flow goes ahead: allowed, or refused in audit mode.
    pub fn proceeds(&self) -> bool {
        self.allowed || !self.enforced
    }
}

/// What the network says of its peers: each identity's own tags (a tailnet's `tag:…`),
/// which the network vouches for. Kept per backend, from its peer list.
pub type NetworkTags = BTreeMap<String, Vec<String>>;

/// The local layer: refusals set at runtime, kept in the state directory.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Local {
    /// Refused kinds of flow, numbered `deny#<n>` by their place.
    #[serde(default)]
    pub deny: Vec<Entry>,
}

/// Everything a decision is made from, compiled: swapped whole.
struct Compiled {
    mode: Mode,
    engine: Engine,
}

enum Engine {
    #[cfg(not(feature = "policy"))]
    List(list::List),
    #[cfg(feature = "policy")]
    Cedar(cedar::Cedar),
}

/// The live rules (ADR-0016).
pub struct Rules {
    live: ArcSwap<Compiled>,
    /// The decisions made, by direction and outcome (`in_allowed`, `out_refused`, …).
    tally: std::sync::Mutex<BTreeMap<&'static str, u64>>,
    base: std::sync::Mutex<Sources>,
    /// Where the local layer is kept; None: not kept (tests, embedders without one).
    local_file: Option<PathBuf>,
}

/// What the rules are compiled from.
#[derive(Clone, Default)]
struct Sources {
    base: RouterConfig,
    /// Policy files' text, read once per change of the base.
    policy_text: Vec<(String, String)>,
    local: Local,
    network: HashMap<String, NetworkTags>,
}

impl fmt::Debug for Rules {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Rules").field("mode", &self.mode()).finish()
    }
}

impl Rules {
    /// Rules from the base and the local layer kept in `local_file` (read when it exists).
    pub fn new(base: RouterConfig, local_file: Option<PathBuf>) -> Result<Rules> {
        let local = match &local_file {
            Some(f) => read_local(f)?,
            None => Local::default(),
        };
        let policy_text = read_policies(&base.policies)?;
        let sources = Sources { base, policy_text, local, network: HashMap::new() };
        let compiled = compile(&sources)?;
        Ok(Rules { live: ArcSwap::from_pointee(compiled), tally: Default::default(), base: std::sync::Mutex::new(sources), local_file })
    }

    /// Whether refusals are enforced.
    pub fn mode(&self) -> Mode {
        self.live.load().mode
    }

    /// One more decision of the kind `what` (`in_allowed`, `in_refused`, `in_audited`, …).
    pub fn count(&self, what: &'static str) {
        *self.tally.lock().unwrap().entry(what).or_default() += 1;
    }

    /// The router as `sandhi status` shows it: its mode, what its rules hold and the
    /// decisions made.
    pub fn report(&self) -> serde_json::Value {
        let s = self.base.lock().unwrap();
        serde_json::json!({
            "mode": self.mode(),
            "machines": s.base.machines.len(),
            "allow": s.base.allow.len(),
            "policy_files": s.base.policies.len(),
            "deny": s.local.deny.len(),
            "counters": *self.tally.lock().unwrap(),
        })
    }

    /// Decides `flow`. Never blocks on a change being made.
    pub fn decide(&self, flow: &Flow) -> Verdict {
        let c = self.live.load();
        let (allowed, by) = match &c.engine {
            #[cfg(not(feature = "policy"))]
            Engine::List(l) => l.decide(flow),
            #[cfg(feature = "policy")]
            Engine::Cedar(e) => e.decide(flow),
        };
        Verdict { allowed, by, enforced: c.mode == Mode::Enforce }
    }

    /// Changes what is compiled from, checks it whole and swaps it in; on an error nothing
    /// changes.
    fn change(&self, f: impl FnOnce(&mut Sources) -> Result<()>) -> Result<()> {
        let mut sources = self.base.lock().unwrap();
        let mut next = sources.clone();
        f(&mut next)?;
        let compiled = compile(&next)?;
        self.live.store(Arc::new(compiled));
        *sources = next;
        Ok(())
    }

    /// A new base: the config file's `[router]` (or, later, the hub's bundle).
    pub fn set_base(&self, base: RouterConfig) -> Result<()> {
        let text = read_policies(&base.policies)?;
        self.change(|s| {
            s.base = base;
            s.policy_text = text;
            Ok(())
        })
    }

    /// What `backend`'s network says of its peers' tags, from its peer list.
    pub fn set_network_tags(&self, backend: &str, tags: NetworkTags) -> Result<()> {
        self.change(|s| {
            s.network.insert(backend.to_string(), tags);
            Ok(())
        })
    }

    /// The local layer's refusals.
    pub fn local(&self) -> Local {
        self.base.lock().unwrap().local.clone()
    }

    /// Adds a refusal to the local layer and keeps it; returns its id (`deny#<n>`).
    pub fn deny(&self, entry: Entry) -> Result<String> {
        let mut id = String::new();
        self.change(|s| {
            check_entry(&entry)?;
            s.local.deny.push(entry);
            id = format!("deny#{}", s.local.deny.len());
            Ok(())
        })?;
        self.keep_local()?;
        Ok(id)
    }

    /// Removes the local layer's refusal `deny#<n>`, and keeps the layer.
    pub fn undeny(&self, id: &str) -> Result<()> {
        let n: usize = id.strip_prefix("deny#").and_then(|n| n.parse().ok()).context("a refusal is named deny#<n>")?;
        self.change(|s| {
            if n == 0 || n > s.local.deny.len() {
                bail!("no refusal {id}");
            }
            s.local.deny.remove(n - 1);
            Ok(())
        })?;
        self.keep_local()
    }

    fn keep_local(&self) -> Result<()> {
        let Some(file) = &self.local_file else { return Ok(()) };
        let local = self.local();
        let text = serde_json::to_string_pretty(&local)?;
        let tmp = file.with_extension("tmp");
        std::fs::write(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
        std::fs::rename(&tmp, file).with_context(|| format!("replacing {}", file.display()))
    }
}

fn read_local(file: &Path) -> Result<Local> {
    match std::fs::read_to_string(file) {
        Ok(text) => {
            let local: Local = serde_json::from_str(&text).with_context(|| format!("{}", file.display()))?;
            for e in &local.deny {
                check_entry(e).with_context(|| format!("{}", file.display()))?;
            }
            Ok(local)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Local::default()),
        Err(e) => Err(e).with_context(|| format!("reading {}", file.display())),
    }
}

fn read_policies(files: &[PathBuf]) -> Result<Vec<(String, String)>> {
    if !files.is_empty() && !cfg!(feature = "policy") {
        bail!("[router] policies need sandhi built with the `policy` feature");
    }
    files
        .iter()
        .map(|f| {
            let text = std::fs::read_to_string(f).with_context(|| format!("reading {}", f.display()))?;
            Ok((f.display().to_string(), text))
        })
        .collect()
}

fn compile(s: &Sources) -> Result<Compiled> {
    for (i, e) in s.base.allow.iter().enumerate() {
        check_entry(e).with_context(|| format!("[router] allow #{}", i + 1))?;
    }
    for (name, m) in &s.base.machines {
        for id in &m.ids {
            check_id(id).with_context(|| format!("[router] machine {name}"))?;
        }
    }
    let model = list::Model::new(s);
    #[cfg(feature = "policy")]
    let engine = Engine::Cedar(cedar::Cedar::new(&model, s)?);
    #[cfg(not(feature = "policy"))]
    let engine = Engine::List(list::List::new(model));
    Ok(Compiled { mode: s.base.mode, engine })
}

/// The user this process runs as, by its uid (not `$USER`, which a service may lack): the
/// principal of this machine's outbound flows.
pub fn local_user() -> Option<String> {
    // SAFETY: getpwuid's record is read at once, before any other call could reuse it
    unsafe {
        let pw = libc::getpwuid(libc::getuid());
        if pw.is_null() || (*pw).pw_name.is_null() {
            return None;
        }
        std::ffi::CStr::from_ptr((*pw).pw_name).to_str().ok().map(String::from)
    }
}

/// An identity is `tailnet:<backend>:<id>` or `iroh:<endpoint id>`.
fn check_id(id: &str) -> Result<()> {
    match id.split(':').collect::<Vec<_>>().as_slice() {
        ["tailnet", b, n] if !b.is_empty() && !n.is_empty() => Ok(()),
        ["iroh", n] if !n.is_empty() => Ok(()),
        _ => bail!("{id:?} is not an identity: tailnet:<backend>:<stable node ID> or iroh:<endpoint id>"),
    }
}

/// Who a rule names: `*`, `machine:<name>`, `tag:<sandhi tag>`, `net:<network tag>`,
/// `user:<local user>`, or an identity.
fn check_who(who: &str) -> Result<()> {
    match who.split_once(':') {
        _ if who == "*" => Ok(()),
        Some(("machine" | "tag" | "net" | "user", rest)) if !rest.is_empty() => Ok(()),
        _ => check_id(who).map_err(|_| anyhow::anyhow!("{who:?}: name *, machine:, tag:, net:, user: or an identity")),
    }
}

fn check_entry(e: &Entry) -> Result<()> {
    for w in e.from.iter().chain(&e.to) {
        check_who(w)?;
    }
    for p in &e.ports {
        parse_ports(p)?;
    }
    if e.to_backend.is_some() && e.direction != Some(Direction::Across) {
        bail!("to_backend is for direction = \"across\"");
    }
    Ok(())
}

fn parse_ports(p: &str) -> Result<(u16, u16)> {
    let range = match p.split_once('-') {
        Some((a, b)) => (a.trim().parse()?, b.trim().parse()?),
        None => {
            let n = p.trim().parse()?;
            (n, n)
        }
    };
    if range.0 > range.1 {
        bail!("ports {p:?}: the first is above the last");
    }
    Ok(range)
}

#[cfg(test)]
mod tests;
