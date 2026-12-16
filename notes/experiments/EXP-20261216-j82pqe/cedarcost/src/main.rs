//! EXP-20261216-j82pqe: a Cedar decision on sandhi's data path. `cedarcost <machines>...`:
//! for each fleet size, entities and policies generated, then Q1 (decisions, the request
//! built per flow), Q2 (a cache), Q3 (parse, validate, and decisions during swaps).

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use arc_swap::ArcSwap;
use cedar_policy::{
    Authorizer, Context, Decision, Entities, EntityUid, PolicySet, Request, Schema, ValidationMode, Validator,
};
use serde_json::{Value, json};

const SCHEMA: &str = r#"
namespace Sandhi {
  entity Tag;
  entity Group in [Group];
  entity Backend in [Tag];
  // a machine as sandhi knows it across networks
  entity Machine in [Group, Tag];
  // its identity on one backend: a tailnet's stable node ID, an iroh endpoint id
  entity Identity in [Machine, Tag] { backend: Backend };
  // a port on a machine
  entity Port in [Machine] { number: Long, udp: Bool };
  action inbound appliesTo { principal: [Identity], resource: [Port], context: { backend: Backend } };
  action outbound appliesTo { principal: [Machine], resource: [Port], context: { backend: Backend } };
  action across appliesTo { principal: [Identity], resource: [Port], context: { from: Backend, to: Backend } };
}
"#;

const BACKENDS: [&str; 3] = ["leoank", "runxi", "anklab-iroh"];
const ROLES: usize = 5;

fn uid(kind: &str, id: &str) -> Value {
    json!({"type": format!("Sandhi::{kind}"), "id": id})
}

struct Fleet {
    entities: Entities,
    policies: String,
    /// (identity, its backend, a machine's port) for inbound requests
    inbound: Vec<(String, String, String)>,
}

fn fleet(n: usize, schema: &Schema) -> Fleet {
    let groups = (n / 5).max(1);
    let mut e = Vec::new();
    for r in 0..ROLES {
        e.push(json!({"uid": uid("Tag", &format!("role{r}")), "attrs": {}, "parents": []}));
    }
    e.push(json!({"uid": uid("Tag", "network"), "attrs": {}, "parents": []}));
    for b in BACKENDS {
        e.push(json!({"uid": uid("Backend", b), "attrs": {}, "parents": [uid("Tag", "network")]}));
    }
    for g in 0..groups {
        e.push(json!({"uid": uid("Group", &format!("g{g}")), "attrs": {}, "parents": []}));
    }
    let mut ids = Vec::new();
    let mut ports = Vec::new();
    for m in 0..n {
        let mname = format!("m{m}");
        e.push(json!({"uid": uid("Machine", &mname), "attrs": {},
            "parents": [uid("Group", &format!("g{}", m % groups)), uid("Tag", &format!("role{}", m % ROLES))]}));
        for b in BACKENDS {
            let id = format!("{b}/{m:06}xyzCNTRL");
            e.push(json!({"uid": uid("Identity", &id), "attrs": {"backend": {"__entity": {"type": "Sandhi::Backend", "id": b}}},
                "parents": [uid("Machine", &mname)]}));
            ids.push((id, b.to_string()));
        }
        for (port, udp) in std::iter::once((22, false)).chain((60001..=60010).map(|p| (p, true))) {
            let pid = format!("{mname}/{port}");
            e.push(json!({"uid": uid("Port", &pid), "attrs": {"number": port, "udp": udp}, "parents": [uid("Machine", &mname)]}));
            ports.push(pid);
        }
    }
    let entities = Entities::from_json_value(Value::Array(e), Some(schema)).expect("entities");
    // the fleet's rules, as the fleet might write them, then one per group
    let mut p = String::from(
        r#"
permit(principal in Sandhi::Tag::"role0", action == Sandhi::Action::"inbound", resource)
  when { resource.number == 22 };
permit(principal, action == Sandhi::Action::"inbound", resource)
  when { resource.udp && resource.number >= 60001 && resource.number <= 60010 && principal in Sandhi::Tag::"role1" };
forbid(principal in Sandhi::Tag::"role4", action, resource)
  when { context has backend && context.backend == Sandhi::Backend::"runxi" };
permit(principal, action == Sandhi::Action::"outbound", resource)
  unless { resource in Sandhi::Tag::"role3" };
permit(principal in Sandhi::Tag::"role2", action == Sandhi::Action::"across", resource)
  when { context.to == Sandhi::Backend::"anklab-iroh" };
forbid(principal, action == Sandhi::Action::"inbound", resource)
  when { resource.number == 60010 && context.backend == Sandhi::Backend::"leoank" };
permit(principal in Sandhi::Tag::"role3", action == Sandhi::Action::"inbound", resource in Sandhi::Tag::"role3");
permit(principal, action == Sandhi::Action::"inbound", resource in Sandhi::Machine::"m0")
  when { resource.number == 22 && context.backend == Sandhi::Backend::"anklab-iroh" };
"#,
    );
    for g in 0..groups {
        p.push_str(&format!(
            "permit(principal in Sandhi::Group::\"g{g}\", action == Sandhi::Action::\"inbound\", resource in Sandhi::Group::\"g{g}\");\n"
        ));
    }
    let mut inbound = Vec::new();
    let mut x: u64 = 0x9e3779b97f4a7c15;
    for _ in 0..20_000 {
        // a fixed pseudo-random draw, the same each run
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let (id, b) = &ids[(x % ids.len() as u64) as usize];
        let port = &ports[((x >> 20) % ports.len() as u64) as usize];
        inbound.push((id.clone(), b.clone(), port.clone()));
    }
    Fleet { entities, policies: p, inbound }
}

fn request(schema: &Schema, id: &str, backend: &str, port: &str) -> Request {
    let p: EntityUid = format!("Sandhi::Identity::{id:?}").parse().unwrap();
    let a: EntityUid = r#"Sandhi::Action::"inbound""#.parse().unwrap();
    let r: EntityUid = format!("Sandhi::Port::{port:?}").parse().unwrap();
    let ctx = Context::from_json_value(
        json!({"backend": {"__entity": {"type": "Sandhi::Backend", "id": backend}}}),
        Some((schema, &a)),
    )
    .unwrap();
    Request::new(p, a, r, ctx, Some(schema)).unwrap()
}

fn pct(mut v: Vec<Duration>) -> String {
    v.sort();
    let us = |d: Duration| d.as_secs_f64() * 1e6;
    format!("p50 {:.2} µs, p99 {:.2} µs, max {:.1} µs (n={})", us(v[v.len() / 2]), us(v[v.len() * 99 / 100]), us(v[v.len() - 1]), v.len())
}

fn parse_validate(schema: &Schema, text: &str) -> PolicySet {
    let set: PolicySet = text.parse().expect("policies parse");
    let r = Validator::new(schema.clone()).validate(&set, ValidationMode::Strict);
    assert!(r.validation_passed(), "{r}");
    set
}

fn main() {
    let (schema, _) = Schema::from_cedarschema_str(SCHEMA).expect("schema");
    let sizes: Vec<usize> = std::env::args().skip(1).map(|a| a.parse().unwrap()).collect();
    for n in sizes {
        let t0 = Instant::now();
        let f = fleet(n, &schema);
        let built = t0.elapsed();
        let t0 = Instant::now();
        let set = parse_validate(&schema, &f.policies);
        let pv = t0.elapsed();
        println!(
            "== {n} machines: {} entities, {} policies; entities built in {:.1} ms; policies parsed and validated in {:.2} ms",
            f.entities.iter().count(),
            set.policies().count(),
            built.as_secs_f64() * 1e3,
            pv.as_secs_f64() * 1e3
        );
        let auth = Authorizer::new();
        // Q1: the request built per flow, then decided
        let (mut whole, mut decide, mut allowed) = (Vec::new(), Vec::new(), 0);
        for (id, b, port) in &f.inbound {
            let t0 = Instant::now();
            let r = request(&schema, id, b, port);
            let t1 = Instant::now();
            let d = auth.is_authorized(&r, &set, &f.entities).decision();
            let t2 = Instant::now();
            allowed += (d == Decision::Allow) as usize;
            whole.push(t2 - t0);
            decide.push(t2 - t1);
        }
        println!("  Q1 decide only:          {}", pct(decide));
        println!("  Q1 build request+decide: {}  ({allowed} of {} allowed)", pct(whole), f.inbound.len());
        // Q2: a cache keyed by the request, every request seen once before
        let mut cache: HashMap<(String, String, String), bool> = HashMap::new();
        for (id, b, port) in &f.inbound {
            let d = auth.is_authorized(&request(&schema, id, b, port), &set, &f.entities).decision() == Decision::Allow;
            cache.insert((id.clone(), b.clone(), port.clone()), d);
        }
        let mut hits = Vec::new();
        for k in &f.inbound {
            let t0 = Instant::now();
            let hit = cache.get(k).copied();
            hits.push(t0.elapsed());
            assert!(hit.is_some());
        }
        println!("  Q2 cache hit:            {}", pct(hits));
        // Q3: decisions on one thread while another parses, validates and swaps a set every 10 ms
        let live = Arc::new(ArcSwap::from_pointee(set));
        let decide_for = |live: &Arc<ArcSwap<PolicySet>>, secs: f64| {
            let mut v = Vec::new();
            let end = Instant::now() + Duration::from_secs_f64(secs);
            let mut i = 0;
            while Instant::now() < end {
                let (id, b, port) = &f.inbound[i % f.inbound.len()];
                i += 1;
                let t0 = Instant::now();
                let r = request(&schema, id, b, port);
                let _ = auth.is_authorized(&r, &live.load(), &f.entities);
                v.push(t0.elapsed());
            }
            v
        };
        let calm = decide_for(&live, 1.0);
        let stop = Arc::new(AtomicBool::new(false));
        let swapper = {
            let (live, stop, schema, text) = (live.clone(), stop.clone(), schema.clone(), f.policies.clone());
            std::thread::spawn(move || {
                let mut swaps = 0;
                while !stop.load(Ordering::Relaxed) {
                    live.store(Arc::new(parse_validate(&schema, &text)));
                    swaps += 1;
                    std::thread::sleep(Duration::from_millis(10));
                }
                swaps
            })
        };
        let busy = decide_for(&live, 1.0);
        stop.store(true, Ordering::Relaxed);
        let swaps = swapper.join().unwrap();
        println!("  Q3 decisions, no swaps:  {}", pct(calm));
        println!("  Q3 decisions, {swaps} swaps: {}", pct(busy));
    }
}
