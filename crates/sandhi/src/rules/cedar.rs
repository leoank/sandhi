//! The rules in Cedar (ADR-0016, the `policy` feature): the policy files, the allow entries as
//! `permit`s and the local refusals as `forbid`s, in one set validated strictly against the
//! schema; machines, identities, tags and the local user as entities. A flow's request is
//! built from type names parsed once ([[EXP-20261216-j82pqe]]: parsing was two thirds of a
//! decision).

use std::collections::BTreeSet;

use anyhow::{Context as _, Result, anyhow, bail};
use cedar_policy::{
    Authorizer, Context, Decision, Entities, EntityId, EntityTypeName, EntityUid, Policy, PolicyId, PolicySet,
    Request, RestrictedExpression, Schema, ValidationMode, Validator,
};
use serde_json::{Value, json};

use crate::config::Protocol;

use super::list::Model;
use super::{Direction, Entry, Flow, Sources, parse_ports};

/// The schema policies are written against; `Sandhi::` names.
pub const SCHEMA: &str = r#"
namespace Sandhi {
  // sandhi's tags, and a network's (`net:tag:neusis`)
  entity Tag in [Tag];
  entity Machine in [Tag];
  // a machine's identity on one backend: `tailnet:<backend>:<stable node ID>`, `iroh:<endpoint id>`
  entity Identity in [Machine, Tag];
  // a local user of this machine
  entity User in [Machine];
  // this machine's port on a backend: `<backend>/<port>/<protocol>`
  entity Port;
  action "in" appliesTo { principal: [Identity], resource: [Port],
    context: { backend: String, port: Long, protocol: String } };
  action "out" appliesTo { principal: [User], resource: [Identity],
    context: { backend: String, port: Long, protocol: String } };
  action "across" appliesTo { principal: [Identity], resource: [Identity],
    context: { backend: String, to_backend: String, port: Long, protocol: String } };
}
"#;

pub(super) struct Cedar {
    policies: PolicySet,
    entities: Entities,
    authorizer: Authorizer,
    identity: EntityTypeName,
    user: EntityTypeName,
    port: EntityTypeName,
    actions: [EntityUid; 3],
}

/// A protocol as the context names it.
fn protocol_name(p: Protocol) -> &'static str {
    match p {
        Protocol::Tcp => "tcp",
        Protocol::Udp => "udp",
    }
}

fn uid(kind: &str, id: &str) -> Value {
    json!({"type": format!("Sandhi::{kind}"), "id": id})
}

fn lit(s: &str) -> String {
    serde_json::to_string(s).expect("a string")
}

/// A rule's `who` as a Cedar condition on `var` (`principal` or `resource`).
fn who_cond(var: &str, who: &str) -> String {
    match who.split_once(':') {
        _ if who == "*" => "true".into(),
        Some(("machine", m)) => format!("{var} in Sandhi::Machine::{}", lit(m)),
        Some(("tag", t)) => format!("{var} in Sandhi::Tag::{}", lit(t)),
        Some(("net", t)) => format!("{var} in Sandhi::Tag::{}", lit(&format!("net:{t}"))),
        Some(("user", u)) => format!("{var} == Sandhi::User::{}", lit(u)),
        _ => format!("{var} == Sandhi::Identity::{}", lit(who)),
    }
}

fn any_of(conds: Vec<String>) -> String {
    if conds.is_empty() { "true".into() } else { format!("({})", conds.join(" || ")) }
}

/// An entry as a `permit` or `forbid`.
fn entry_policy(effect: &str, e: &Entry) -> String {
    let action = match e.direction {
        Some(Direction::In) => r#"action == Sandhi::Action::"in""#,
        Some(Direction::Out) => r#"action == Sandhi::Action::"out""#,
        Some(Direction::Across) => r#"action == Sandhi::Action::"across""#,
        None => "action",
    };
    let mut when = Vec::new();
    when.push(any_of(e.from.iter().map(|w| who_cond("principal", w)).collect()));
    when.push(any_of(e.to.iter().map(|w| who_cond("resource", w)).collect()));
    if let Some(b) = &e.backend {
        when.push(format!("context.backend == {}", lit(b)));
    }
    if let Some(b) = &e.to_backend {
        when.push(format!("context.to_backend == {}", lit(b)));
    }
    let ports: Vec<String> = e
        .ports
        .iter()
        .filter_map(|p| parse_ports(p).ok())
        .map(|(a, b)| if a == b { format!("context.port == {a}") } else { format!("(context.port >= {a} && context.port <= {b})") })
        .collect();
    when.push(any_of(ports));
    if let Some(p) = e.protocol {
        when.push(format!("context.protocol == {}", lit(protocol_name(p))));
    }
    // `to` names a peer: not a thing for `in`, whose resource is this machine's port
    if e.direction == Some(Direction::In) && !e.to.is_empty() {
        when.push("false".into());
    }
    format!("{effect}(principal, {action}, resource) when {{ {} }};", when.join(" && "))
}

impl Cedar {
    pub fn new(model: &Model, s: &Sources) -> Result<Cedar> {
        let (schema, _) = Schema::from_cedarschema_str(SCHEMA).map_err(|e| anyhow!("the schema: {e}"))?;
        let mut set = PolicySet::new();
        let mut add = |id: String, text: &str| -> Result<()> {
            let p = Policy::parse(Some(PolicyId::new(&id)), text).map_err(|e| anyhow!("{id}: {e}"))?;
            set.add(p).map_err(|e| anyhow!("{id}: {e}"))
        };
        for (i, e) in model.allow.iter().enumerate() {
            add(format!("allow#{}", i + 1), &entry_policy("permit", e))?;
        }
        for (i, e) in model.deny.iter().enumerate() {
            add(format!("deny#{}", i + 1), &entry_policy("forbid", e))?;
        }
        for (file, text) in &s.policy_text {
            let parsed: PolicySet = text.parse().map_err(|e| anyhow!("{file}: {e}"))?;
            for (i, p) in parsed.policies().enumerate() {
                let p = p.new_id(PolicyId::new(format!("{file}#{}", i + 1)));
                set.add(p).map_err(|e| anyhow!("{file}: {e}"))?;
            }
            if parsed.templates().next().is_some() {
                bail!("{file}: templates are not used");
            }
        }
        let checked = Validator::new(schema.clone()).validate(&set, ValidationMode::Strict);
        if !checked.validation_passed() {
            bail!("the policies do not fit the schema: {checked}");
        }
        let entities = entities(model, &schema)?;
        let action = |a: &str| -> EntityUid { format!("Sandhi::Action::{}", lit(a)).parse().expect("an action") };
        let ty = |t: &str| -> EntityTypeName { t.parse().expect("a type") };
        Ok(Cedar {
            policies: set,
            entities,
            authorizer: Authorizer::new(),
            identity: ty("Sandhi::Identity"),
            user: ty("Sandhi::User"),
            port: ty("Sandhi::Port"),
            actions: [action("in"), action("out"), action("across")],
        })
    }

    pub fn decide(&self, flow: &Flow) -> (bool, Vec<String>) {
        let id = |t: &EntityTypeName, s: &str| EntityUid::from_type_name_and_id(t.clone(), EntityId::new(s));
        let s = |v: &str| RestrictedExpression::new_string(v.to_string());
        let (principal, action, resource, pairs) = match flow {
            Flow::In { backend, caller, port, protocol } => (
                id(&self.identity, caller),
                &self.actions[0],
                id(&self.port, &format!("{backend}/{port}/{}", protocol_name(*protocol))),
                vec![("backend", s(backend)), ("port", RestrictedExpression::new_long(*port as i64)), ("protocol", s(protocol_name(*protocol)))],
            ),
            Flow::Out { backend, user, peer, port, protocol } => (
                id(&self.user, user),
                &self.actions[1],
                id(&self.identity, peer),
                vec![("backend", s(backend)), ("port", RestrictedExpression::new_long(*port as i64)), ("protocol", s(protocol_name(*protocol)))],
            ),
            Flow::Across { from, to, caller, target, port, protocol } => (
                id(&self.identity, caller),
                &self.actions[2],
                id(&self.identity, target),
                vec![
                    ("backend", s(from)),
                    ("to_backend", s(to)),
                    ("port", RestrictedExpression::new_long(*port as i64)),
                    ("protocol", s(protocol_name(*protocol))),
                ],
            ),
        };
        let context = match Context::from_pairs(pairs.into_iter().map(|(k, v)| (k.to_string(), v))) {
            Ok(c) => c,
            Err(e) => return (false, vec![format!("error: {e}")]),
        };
        // built by this code from the schema's own shapes: not validated again per flow
        let request = match Request::new(principal, action.clone(), resource, context, None) {
            Ok(r) => r,
            Err(e) => return (false, vec![format!("error: {e}")]),
        };
        let response = self.authorizer.is_authorized(&request, &self.policies, &self.entities);
        let mut by: Vec<String> = response.diagnostics().reason().map(|p| p.to_string()).collect();
        by.sort();
        if by.is_empty() {
            by.push("default".into());
        }
        (response.decision() == Decision::Allow, by)
    }
}

/// Machines, their identities, sandhi's and the networks' tags, and the local user.
fn entities(model: &Model, schema: &Schema) -> Result<Entities> {
    let mut list = Vec::new();
    let mut tags: BTreeSet<String> = BTreeSet::new();
    for (t, all) in &model.tag_closure {
        let parents: Vec<Value> = all.iter().filter(|x| *x != t).map(|x| uid("Tag", x)).collect();
        list.push(json!({"uid": uid("Tag", t), "attrs": {}, "parents": parents}));
        tags.insert(t.clone());
    }
    for (m, mtags) in &model.machine_tags {
        let parents: Vec<Value> = mtags.iter().map(|t| uid("Tag", t)).collect();
        list.push(json!({"uid": uid("Machine", m), "attrs": {}, "parents": parents}));
    }
    // each identity once: its machine, and what its network says of it
    let mut ids: std::collections::BTreeMap<String, Vec<Value>> = Default::default();
    for (id, m) in &model.machine_of {
        ids.entry(id.clone()).or_default().push(uid("Machine", m));
    }
    for peers in model.network.values() {
        for (id, net) in peers {
            for t in net {
                let name = format!("net:{t}");
                if tags.insert(name.clone()) {
                    list.push(json!({"uid": uid("Tag", &name), "attrs": {}, "parents": []}));
                }
                ids.entry(id.clone()).or_default().push(uid("Tag", &name));
            }
        }
    }
    for (id, parents) in ids {
        list.push(json!({"uid": uid("Identity", &id), "attrs": {}, "parents": parents}));
    }
    for user in &model.users {
        let parents: Vec<Value> = model.this.iter().map(|m| uid("Machine", m)).collect();
        list.push(json!({"uid": uid("User", user), "attrs": {}, "parents": parents}));
    }
    Entities::from_json_value(Value::Array(list), Some(schema)).context("the rules' entities")
}
