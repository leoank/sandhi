//! One table of flows decided by whichever engine the build has: the allow-list, or Cedar
//! with the `policy` feature; both must agree.

use super::*;

const KARKINOS_TS: &str = "tailnet:leoank:nKarkinosCNTRL";
const KARKINOS_IROH: &str = "iroh:86e01eed";
const SPARK_TS: &str = "tailnet:leoank:nSparkCNTRL";
const STRANGER: &str = "tailnet:leoank:nStrangerCNTRL";

fn base() -> RouterConfig {
    let toml = format!(
        r#"
mode = "enforce"
this = "rogue"

[machines.karkinos]
ids = ["{KARKINOS_TS}", "{KARKINOS_IROH}"]
tags = ["lab"]

[machines.lgspark4]
ids = ["{SPARK_TS}"]
tags = ["spark"]

[machines.rogue]
ids = ["tailnet:leoank:nRogueCNTRL"]
tags = ["laptop"]

[tags]
lab = ["fleet"]
spark = ["fleet"]
laptop = ["fleet"]

# ssh in from the fleet, on any backend
[[allow]]
direction = "in"
from = ["tag:fleet"]
ports = ["22"]
protocol = "tcp"

# mosh in from the lab, on leoank only
[[allow]]
direction = "in"
backend = "leoank"
from = ["tag:lab"]
ports = ["60001-60010"]
protocol = "udp"

# anything tagged by the tailnet as neusis to port 7465
[[allow]]
direction = "in"
from = ["net:tag:neusis"]
ports = ["7465"]

# out: the fleet's machines, from this machine's user
[[allow]]
direction = "out"
from = ["machine:rogue"]
to = ["tag:fleet"]

# across: sparks to karkinos over iroh, ssh only
[[allow]]
direction = "across"
backend = "leoank"
to_backend = "anklab-iroh"
from = ["tag:spark"]
to = ["machine:karkinos"]
ports = ["22"]
"#
    );
    toml::from_str(&toml).unwrap()
}

fn user() -> String {
    local_user().expect("this process's user")
}

fn inbound(backend: &str, caller: &str, port: u16, protocol: Protocol) -> Flow {
    Flow::In { backend: backend.into(), caller: caller.into(), port, protocol }
}

#[test]
fn the_table_decides_as_written() {
    let r = Rules::new(base(), None).unwrap();
    let tags = NetworkTags::from([(STRANGER.to_string(), vec!["tag:neusis".to_string()])]);
    r.set_network_tags("leoank", tags).unwrap();
    let (tcp, udp) = (Protocol::Tcp, Protocol::Udp);
    let cases: Vec<(&str, Flow, bool)> = vec![
        ("ssh in from the lab, through a tag in a tag", inbound("leoank", KARKINOS_TS, 22, tcp), true),
        ("ssh in from the lab over iroh", inbound("anklab-iroh", KARKINOS_IROH, 22, tcp), true),
        ("ssh in from a stranger", inbound("leoank", STRANGER, 22, tcp), false),
        ("ssh in over udp is not ssh", inbound("leoank", KARKINOS_TS, 22, udp), false),
        ("mosh in from the lab on leoank", inbound("leoank", KARKINOS_TS, 60005, udp), true),
        ("mosh in from the lab, out of range", inbound("leoank", KARKINOS_TS, 60011, udp), false),
        ("mosh in from a spark (not lab)", inbound("leoank", SPARK_TS, 60005, udp), false),
        ("mosh in from the lab on iroh (leoank only)", inbound("anklab-iroh", KARKINOS_IROH, 60005, udp), false),
        ("the tailnet's own tag", inbound("leoank", STRANGER, 7465, tcp), true),
        ("a stranger on another tailnet, which says nothing of it", inbound("runxi", "tailnet:runxi:nStrangerCNTRL", 7465, tcp), false),
        (
            "out from this machine's user to the fleet",
            Flow::Out { backend: "leoank".into(), user: user(), peer: SPARK_TS.into(), port: 22, protocol: tcp },
            true,
        ),
        (
            "out to a stranger",
            Flow::Out { backend: "leoank".into(), user: user(), peer: STRANGER.into(), port: 22, protocol: tcp },
            false,
        ),
        (
            "out from a user sandhi does not know",
            Flow::Out { backend: "leoank".into(), user: "mallory".into(), peer: SPARK_TS.into(), port: 22, protocol: tcp },
            false,
        ),
        (
            "across: a spark to karkinos over iroh",
            Flow::Across {
                from: "leoank".into(),
                to: "anklab-iroh".into(),
                caller: SPARK_TS.into(),
                target: KARKINOS_IROH.into(),
                port: 22,
                protocol: tcp,
            },
            true,
        ),
        (
            "across: the lab to karkinos (not a spark)",
            Flow::Across {
                from: "leoank".into(),
                to: "anklab-iroh".into(),
                caller: KARKINOS_TS.into(),
                target: KARKINOS_IROH.into(),
                port: 22,
                protocol: tcp,
            },
            false,
        ),
        (
            "across to another backend than the rule's",
            Flow::Across {
                from: "leoank".into(),
                to: "runxi".into(),
                caller: SPARK_TS.into(),
                target: KARKINOS_IROH.into(),
                port: 22,
                protocol: tcp,
            },
            false,
        ),
    ];
    let mut wrong = Vec::new();
    for (what, flow, allowed) in &cases {
        let v = r.decide(flow);
        if v.allowed != *allowed {
            wrong.push(format!("{what}: {v:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    // the rule that decided is named
    assert_eq!(r.decide(&inbound("leoank", KARKINOS_TS, 22, tcp)).by, ["allow#1"]);
    assert_eq!(r.decide(&inbound("leoank", STRANGER, 22, tcp)).by, ["default"]);
}

#[test]
fn a_local_refusal_narrows_is_kept_and_can_be_taken_back() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("router-local.json");
    let ssh = inbound("leoank", KARKINOS_TS, 22, Protocol::Tcp);
    let r = Rules::new(base(), Some(file.clone())).unwrap();
    assert!(r.decide(&ssh).allowed);
    let id = r
        .deny(Entry { direction: Some(Direction::In), from: vec!["machine:karkinos".into()], ..Default::default() })
        .unwrap();
    assert_eq!(id, "deny#1");
    let v = r.decide(&ssh);
    assert!(!v.allowed && v.enforced && !v.proceeds(), "{v:?}");
    assert!(v.by.contains(&"deny#1".to_string()), "{v:?}");
    // kept: a new start reads it
    let again = Rules::new(base(), Some(file.clone())).unwrap();
    assert!(!again.decide(&ssh).allowed);
    again.undeny("deny#1").unwrap();
    assert!(again.decide(&ssh).allowed);
    assert!(Rules::new(base(), Some(file)).unwrap().decide(&ssh).allowed);
    assert!(again.undeny("deny#1").is_err());
}

#[test]
fn audit_mode_lets_a_refused_flow_proceed_and_says_so() {
    let mut b = base();
    b.mode = Mode::Audit;
    let r = Rules::new(b, None).unwrap();
    let v = r.decide(&inbound("leoank", STRANGER, 22, Protocol::Tcp));
    assert!(!v.allowed && !v.enforced && v.proceeds(), "{v:?}");
}

#[test]
fn nothing_written_refuses_everything() {
    let r = Rules::new(RouterConfig { mode: Mode::Enforce, ..Default::default() }, None).unwrap();
    assert!(!r.decide(&inbound("leoank", KARKINOS_TS, 22, Protocol::Tcp)).proceeds());
}

#[test]
fn a_bad_change_is_refused_whole_and_the_rules_in_force_stay() {
    let r = Rules::new(base(), None).unwrap();
    let ssh = inbound("leoank", KARKINOS_TS, 22, Protocol::Tcp);
    let mut bad = base();
    bad.allow.clear();
    bad.machines.get_mut("karkinos").unwrap().ids.push("karkinos.tail1234.ts.net".into());
    let e = r.set_base(bad).unwrap_err();
    assert!(format!("{e:#}").contains("is not an identity"), "{e:#}");
    assert!(r.decide(&ssh).allowed, "the old rules stay");
    let e = r.deny(Entry { from: vec!["karkinos".into()], ..Default::default() }).unwrap_err();
    assert!(format!("{e:#}").contains("machine:"), "{e:#}");
    let e = r.deny(Entry { ports: vec!["60010-60001".into()], ..Default::default() }).unwrap_err();
    assert!(format!("{e:#}").contains("above the last"), "{e:#}");
    assert!(r.local().deny.is_empty());
}

#[test]
fn the_config_file_carries_the_router() {
    let c = crate::config::Config::parse("[router]\nmode = \"enforce\"\n[router.machines.a]\nids = [\"iroh:abc\"]\n").unwrap();
    assert_eq!(c.router.mode, Mode::Enforce);
    assert_eq!(c.router.machines["a"].ids, ["iroh:abc"]);
    assert!(crate::config::Config::parse("[router]\nmood = \"x\"\n").is_err());
}

#[cfg(not(feature = "policy"))]
#[test]
fn policy_files_need_the_feature() {
    let b = RouterConfig { policies: vec!["/x.cedar".into()], ..Default::default() };
    let e = Rules::new(b, None).unwrap_err();
    assert!(format!("{e:#}").contains("`policy` feature"), "{e:#}");
}

#[cfg(feature = "policy")]
mod cedar_only {
    use super::*;

    fn with_policy(text: &str) -> (tempfile::TempDir, RouterConfig) {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("fleet.cedar");
        std::fs::write(&f, text).unwrap();
        let mut b = base();
        b.policies = vec![f];
        (dir, b)
    }

    #[test]
    fn a_policy_file_permits_and_its_forbid_beats_an_allow_entry() {
        let (_d, b) = with_policy(
            r#"
permit(principal in Sandhi::Machine::"lgspark4", action == Sandhi::Action::"in", resource)
  when { context.port == 8080 };
forbid(principal, action == Sandhi::Action::"in", resource)
  when { context.backend == "anklab-iroh" && context.port == 22 };
"#,
        );
        let r = Rules::new(b, None).unwrap();
        let v = r.decide(&inbound("leoank", SPARK_TS, 8080, Protocol::Tcp));
        assert!(v.allowed && v.by[0].ends_with("fleet.cedar#1"), "{v:?}");
        let v = r.decide(&inbound("anklab-iroh", KARKINOS_IROH, 22, Protocol::Tcp));
        assert!(!v.allowed && v.by[0].ends_with("fleet.cedar#2"), "{v:?}");
    }

    #[test]
    fn a_policy_that_does_not_fit_the_schema_is_refused() {
        let (_d, b) = with_policy(r#"permit(principal, action, resource) when { context.colour == "blue" };"#);
        let e = Rules::new(b, None).unwrap_err();
        assert!(format!("{e:#}").contains("do not fit the schema"), "{e:#}");
    }
}

#[cfg(feature = "hub")]
mod hub_bundles {
    use super::*;
    use crate::rules::hub::{Bundle, public_hex};
    use ed25519_dalek::SigningKey;

    fn hub_key() -> SigningKey {
        SigningKey::from_bytes(&[7u8; 32])
    }

    fn node_config(key: &SigningKey) -> RouterConfig {
        let mut c = base();
        c.hub = Some(HubConfig { key: public_hex(key) });
        c
    }

    /// A bundle for rogue that lets only lgspark4 in, on 22.
    fn bundle(version: u64, node: &str) -> Bundle {
        let router: RouterConfig = toml::from_str(&format!(
            "mode = \"enforce\"\n[machines.lgspark4]\nids = [\"{SPARK_TS}\"]\n[[allow]]\ndirection = \"in\"\nfrom = [\"machine:lgspark4\"]\nports = [\"22\"]\n"
        ))
        .unwrap();
        Bundle { version, node: node.into(), router, policies: vec![] }
    }

    #[test]
    fn a_signed_bundle_for_this_machine_becomes_the_base_and_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().join("router-local.json");
        let key = hub_key();
        let r = Rules::new(node_config(&key), Some(local.clone())).unwrap();
        let (lab, spark) = (inbound("leoank", KARKINOS_TS, 22, Protocol::Tcp), inbound("leoank", SPARK_TS, 22, Protocol::Tcp));
        assert!(r.decide(&lab).allowed && r.decide(&spark).allowed, "the file's rules, until a bundle");
        assert_eq!(r.apply_bundle(&bundle(3, "rogue").sign(&key).unwrap()).unwrap(), 3);
        assert!(!r.decide(&lab).allowed && r.decide(&spark).allowed, "the bundle's rules");
        assert_eq!(r.report()["hub"]["bundle"], 3);
        // kept: a new start decides by it
        let again = Rules::new(node_config(&key), Some(local.clone())).unwrap();
        assert!(!again.decide(&lab).allowed && again.decide(&spark).allowed);
        // a reload of the file does not undo it
        again.set_base(node_config(&key)).unwrap();
        assert!(!again.decide(&lab).allowed);
    }

    #[test]
    fn a_bundle_is_refused_unless_the_hub_signed_it_for_this_machine_and_it_is_newer() {
        let key = hub_key();
        let r = Rules::new(node_config(&key), None).unwrap();
        r.apply_bundle(&bundle(3, "rogue").sign(&key).unwrap()).unwrap();
        let refused = |signed: &hub::Signed| format!("{:#}", r.apply_bundle(signed).unwrap_err());
        assert!(refused(&bundle(3, "rogue").sign(&key).unwrap()).contains("not newer"));
        assert!(refused(&bundle(2, "rogue").sign(&key).unwrap()).contains("not newer"));
        assert!(refused(&bundle(4, "karkinos").sign(&key).unwrap()).contains("for karkinos, not rogue"));
        let stranger = SigningKey::from_bytes(&[9u8; 32]);
        assert!(refused(&bundle(4, "rogue").sign(&stranger).unwrap()).contains("not signed by the hub"));
        let mut tampered = bundle(4, "rogue").sign(&key).unwrap();
        tampered.bundle = tampered.bundle.replace("\"version\":4", "\"version\":5");
        assert!(refused(&tampered).contains("not signed by the hub"));
        let mut anchor = bundle(4, "rogue");
        anchor.router.hub = Some(HubConfig { key: public_hex(&stranger) });
        assert!(refused(&anchor.sign(&key).unwrap()).contains("may not name a hub key"));
        assert_eq!(r.report()["hub"]["bundle"], 3, "nothing refused was taken");
    }

    #[test]
    fn a_node_without_a_hub_key_takes_no_bundle() {
        let r = Rules::new(base(), None).unwrap();
        let e = r.apply_bundle(&bundle(1, "rogue").sign(&hub_key()).unwrap()).unwrap_err();
        assert!(format!("{e:#}").contains("takes no bundles"), "{e:#}");
    }
}

#[cfg(not(feature = "hub"))]
#[test]
fn a_hub_key_needs_the_feature() {
    let mut b = base();
    b.hub = Some(HubConfig { key: "00".into() });
    let e = Rules::new(b, None).unwrap_err();
    assert!(format!("{e:#}").contains("`hub` feature"), "{e:#}");
}
