//! The front ends' own report (ADR-0013): each one registers by name and keeps its state, a
//! detail (its address, device or socket) and counters since start, which `sandhi
//! frontends` shows. A front end counts where it already sees each query, flow, ping,
//! connection or caller; bytes are added when a flow ends. Which counters it has is its own.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum State {
    Running,
    Failed { why: String },
    /// Not configured.
    Off,
}

/// One front end's report.
#[derive(Debug)]
pub struct Frontend {
    name: String,
    state: Mutex<State>,
    detail: Mutex<String>,
    counters: Mutex<BTreeMap<&'static str, u64>>,
}

impl Frontend {
    pub fn set(&self, state: State, detail: impl Into<String>) {
        *self.state.lock().unwrap() = state;
        *self.detail.lock().unwrap() = detail.into();
    }

    /// Adds `n` to the counter `what`.
    pub fn add(&self, what: &'static str, n: u64) {
        *self.counters.lock().unwrap().entry(what).or_default() += n;
    }

    /// One more of `what`.
    pub fn count(&self, what: &'static str) {
        self.add(what, 1);
    }

    /// One fewer of `what`, a gauge such as the flows open now.
    pub fn drop_one(&self, what: &'static str) {
        let mut c = self.counters.lock().unwrap();
        let v = c.entry(what).or_default();
        *v = v.saturating_sub(1);
    }

    #[cfg(test)]
    pub fn counter(&self, what: &str) -> u64 {
        self.counters.lock().unwrap().get(what).copied().unwrap_or(0)
    }
}

/// Every front end, by name, in the order of their names.
#[derive(Default)]
pub struct Frontends(Mutex<BTreeMap<String, Arc<Frontend>>>);

impl Frontends {
    /// The front end `name`, registered `off` the first time it is asked for.
    pub fn get(&self, name: &str) -> Arc<Frontend> {
        self.0
            .lock()
            .unwrap()
            .entry(name.to_string())
            .or_insert_with(|| {
                Arc::new(Frontend {
                    name: name.to_string(),
                    state: Mutex::new(State::Off),
                    detail: Mutex::default(),
                    counters: Mutex::default(),
                })
            })
            .clone()
    }

    pub fn report(&self) -> serde_json::Value {
        let list: Vec<Arc<Frontend>> = self.0.lock().unwrap().values().cloned().collect();
        serde_json::Value::Array(list.iter().map(|f| f.report()).collect())
    }
}

impl Frontend {
    fn report(&self) -> serde_json::Value {
        let mut v = serde_json::json!({
            "name": self.name,
            "detail": *self.detail.lock().unwrap(),
            "counters": *self.counters.lock().unwrap(),
        });
        let state = serde_json::to_value(&*self.state.lock().unwrap()).unwrap_or_default();
        if let (Some(v), Some(s)) = (v.as_object_mut(), state.as_object()) {
            v.extend(s.clone());
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_front_end_reports_its_state_detail_and_counters() {
        let all = Frontends::default();
        let dns = all.get("dns");
        dns.set(State::Running, "127.0.0.1:53053");
        dns.count("answered");
        dns.count("answered");
        dns.add("refused", 3);
        let tun = all.get("tun");
        tun.set(State::Failed { why: "no device".into() }, "");
        tun.count("tcp_open");
        tun.drop_one("tcp_open");
        tun.drop_one("tcp_open");
        all.get("control");
        assert_eq!(
            all.report(),
            serde_json::json!([
                {"name": "control", "state": "off", "detail": "", "counters": {}},
                {"name": "dns", "state": "running", "detail": "127.0.0.1:53053", "counters": {"answered": 2, "refused": 3}},
                {"name": "tun", "state": "failed", "why": "no device", "detail": "", "counters": {"tcp_open": 0}},
            ])
        );
        assert!(Arc::ptr_eq(&dns, &all.get("dns")));
    }
}
