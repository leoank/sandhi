//! Who is who, resolved once per change: each identity's machine, each machine's tags with
//! the tags they are in, and what each network says of its peers. Without the `policy`
//! feature, also the engine: refusals first, then the allow entries, else refused.

use std::collections::{BTreeSet, HashMap};

use super::{Direction, Entry, Flow, Sources, parse_ports};

/// The resolved rules.
pub(super) struct Model {
    /// Each identity's machine.
    pub machine_of: HashMap<String, String>,
    /// Each machine's tags, with every tag they are in.
    pub machine_tags: HashMap<String, BTreeSet<String>>,
    /// What each backend's network says of each identity: its tags.
    pub network: HashMap<String, HashMap<String, Vec<String>>>,
    /// Each tag with every tag it is in.
    #[cfg_attr(not(feature = "policy"), allow(dead_code))]
    pub tag_closure: HashMap<String, BTreeSet<String>>,
    /// This machine's name, which its local users are in.
    pub this: Option<String>,
    /// The local users known: the one running sandhi and any a rule names.
    pub users: BTreeSet<String>,
    pub allow: Vec<Entry>,
    pub deny: Vec<Entry>,
}

impl Model {
    pub fn new(s: &Sources) -> Model {
        let tags = &s.base.tags;
        let closure = |t: &str| {
            let mut seen = BTreeSet::new();
            let mut next = vec![t.to_string()];
            while let Some(t) = next.pop() {
                if seen.insert(t.clone()) {
                    next.extend(tags.get(&t).into_iter().flatten().cloned());
                }
            }
            seen
        };
        let mut tag_closure = HashMap::new();
        for t in tags.keys().chain(tags.values().flatten()).chain(s.base.machines.values().flat_map(|m| &m.tags)) {
            tag_closure.entry(t.clone()).or_insert_with(|| closure(t));
        }
        let mut machine_of = HashMap::new();
        let mut machine_tags = HashMap::new();
        for (name, m) in &s.base.machines {
            for id in &m.ids {
                machine_of.insert(id.clone(), name.clone());
            }
            let all: BTreeSet<String> = m.tags.iter().flat_map(|t| tag_closure[t].iter().cloned()).collect();
            machine_tags.insert(name.clone(), all);
        }
        let network = s
            .network
            .iter()
            .map(|(b, t)| (b.clone(), t.iter().map(|(id, tags)| (id.clone(), tags.clone())).collect()))
            .collect();
        let mut users: BTreeSet<String> = super::local_user().into_iter().collect();
        for e in s.base.allow.iter().chain(&s.local.deny) {
            users.extend(e.from.iter().filter_map(|w| w.strip_prefix("user:")).map(String::from));
        }
        Model {
            users,
            machine_of,
            machine_tags,
            network,
            tag_closure,
            this: s.base.this.clone(),
            allow: s.base.allow.clone(),
            deny: s.local.deny.clone(),
        }
    }

    /// Whether `who` names the identity `id`.
    fn names_peer(&self, who: &str, id: &str) -> bool {
        let machine = self.machine_of.get(id);
        match who.split_once(':') {
            _ if who == "*" => true,
            Some(("machine", m)) => machine.is_some_and(|x| x == m),
            Some(("tag", t)) => machine.and_then(|m| self.machine_tags.get(m)).is_some_and(|tags| tags.contains(t)),
            // an identity names its backend (`tailnet:<backend>:…`), so its network's word
            // about it is about it wherever it is looked up
            Some(("net", t)) => self.network.values().filter_map(|n| n.get(id)).flatten().any(|x| x == t),
            Some(("user", _)) => false,
            _ => who == id,
        }
    }

    /// Whether `who` names the local `user`.
    fn names_user(&self, who: &str, user: &str) -> bool {
        let this = self.this.as_deref();
        match who.split_once(':') {
            _ if who == "*" => true,
            Some(("user", u)) => u == user,
            // a known local user is in this machine, and so in its tags
            Some(("machine", m)) => self.users.contains(user) && this == Some(m),
            Some(("tag", t)) => {
                self.users.contains(user) && this.and_then(|m| self.machine_tags.get(m)).is_some_and(|tags| tags.contains(t))
            }
            _ => false,
        }
    }

    /// Whether `e` covers `flow`.
    pub fn covers(&self, e: &Entry, flow: &Flow) -> bool {
        let any = |list: &[String], f: &dyn Fn(&str) -> bool| list.is_empty() || list.iter().any(|w| f(w));
        let (dir, backend, port, protocol) = match flow {
            Flow::In { backend, port, protocol, .. } => (Direction::In, backend, *port, *protocol),
            Flow::Out { backend, port, protocol, .. } => (Direction::Out, backend, *port, *protocol),
            Flow::Across { from, port, protocol, .. } => (Direction::Across, from, *port, *protocol),
        };
        if e.direction.is_some_and(|d| d != dir)
            || e.backend.as_ref().is_some_and(|b| b != backend)
            || e.protocol.is_some_and(|p| p != protocol)
            || !e.ports.is_empty() && !e.ports.iter().any(|p| parse_ports(p).is_ok_and(|(a, b)| a <= port && port <= b))
        {
            return false;
        }
        match flow {
            Flow::In { caller, .. } => any(&e.from, &|w| self.names_peer(w, caller)),
            Flow::Out { user, peer, .. } => {
                any(&e.from, &|w| self.names_user(w, user)) && any(&e.to, &|w| self.names_peer(w, peer))
            }
            Flow::Across { to, caller, target, .. } => {
                e.to_backend.as_ref().is_none_or(|b| b == to)
                    && any(&e.from, &|w| self.names_peer(w, caller))
                    && any(&e.to, &|w| self.names_peer(w, target))
            }
        }
    }
}

/// The engine without a policy language.
#[cfg_attr(feature = "policy", allow(dead_code))]
pub(super) struct List(Model);

#[cfg_attr(feature = "policy", allow(dead_code))]
impl List {
    pub fn new(model: Model) -> List {
        List(model)
    }

    /// Refusals first, then the allow entries, else refused.
    pub fn decide(&self, flow: &Flow) -> (bool, Vec<String>) {
        if let Some(i) = self.0.deny.iter().position(|e| self.0.covers(e, flow)) {
            return (false, vec![format!("deny#{}", i + 1)]);
        }
        if let Some(i) = self.0.allow.iter().position(|e| self.0.covers(e, flow)) {
            return (true, vec![format!("allow#{}", i + 1)]);
        }
        (false, vec!["default".into()])
    }
}
