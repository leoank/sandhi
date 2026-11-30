//! EXP-20261129-32esk5: how quickly, and at what cost, does a tsnet identity learn that a
//! peer joined, left or went offline, by polling `tailscale_status_json` or by LocalAPI's
//! `watch-ipn-bus` through `tailscale_loopback`?
//!
//! `peerprobe <workdir>`, with `SANDHI_EXP_KEY` naming the auth key file (read, never
//! printed). Ephemeral identities on the key's tailnet, their state under `<workdir>`:
//! - A, the observer: measures `status_json` (size, time, CPU), then watches the bus
//!   (mask: InitialStatus | PeerChanges | PeerPatches) and polls `status_json` every 250 ms.
//! - B1 joins, then logs out through its own LocalAPI (a removal).
//! - B2 joins, then closes without logging out (offline; an ephemeral node is deleted by
//!   the control plane some time later). It cannot come back from its state to log out
//!   (RUN-20261127-j811rw, RUN-20261129-32fh13), so it is left to the control plane.
//!
//! Delays are measured from the start of each step (before `up`, logout or close), and
//! both views are waited on together. A logs out at the end. Every event is printed with its time; one `===RESULT===` line last.
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int};
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::IntoRawFd;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

unsafe extern "C" {
    fn tailscale_new() -> c_int;
    fn tailscale_up(sd: c_int) -> c_int;
    fn tailscale_close(sd: c_int) -> c_int;
    fn tailscale_set_dir(sd: c_int, dir: *const c_char) -> c_int;
    fn tailscale_set_hostname(sd: c_int, hostname: *const c_char) -> c_int;
    fn tailscale_set_authkey(sd: c_int, authkey: *const c_char) -> c_int;
    fn tailscale_set_logfd(sd: c_int, fd: c_int) -> c_int;
    fn tailscale_set_ephemeral(sd: c_int, ephemeral: c_int) -> c_int;
    fn tailscale_status_json(sd: c_int, out: *mut *mut c_char) -> c_int;
    fn tailscale_loopback(sd: c_int, addr: *mut c_char, addrlen: usize, proxy: *mut c_char, local: *mut c_char) -> c_int;
    fn tailscale_errmsg(sd: c_int, buf: *mut c_char, buflen: usize) -> c_int;
}

static T0: OnceLock<Instant> = OnceLock::new();
fn now() -> f64 {
    T0.get().unwrap().elapsed().as_secs_f64()
}
macro_rules! say {
    ($($a:tt)*) => {{ println!("{:8.3} {}", now(), format!($($a)*)); }};
}

#[derive(Clone, Copy)]
struct Ts(c_int);

impl Ts {
    fn new(dir: &str, host: &str, key: Option<&str>) -> Ts {
        std::fs::create_dir_all(dir).unwrap();
        let log = File::create(format!("{dir}.tsnet.log")).unwrap().into_raw_fd();
        let c = |s: &str| CString::new(s).unwrap();
        let t = Ts(unsafe { tailscale_new() });
        unsafe {
            t.check(tailscale_set_dir(t.0, c(dir).as_ptr()), "set_dir");
            t.check(tailscale_set_hostname(t.0, c(host).as_ptr()), "set_hostname");
            if let Some(k) = key {
                t.check(tailscale_set_authkey(t.0, c(k).as_ptr()), "set_authkey");
            }
            t.check(tailscale_set_ephemeral(t.0, 1), "set_ephemeral");
            t.check(tailscale_set_logfd(t.0, log), "set_logfd");
        }
        t
    }
    fn up(self) {
        self.check(unsafe { tailscale_up(self.0) }, "up");
    }
    fn status(self) -> String {
        let mut out: *mut c_char = std::ptr::null_mut();
        self.check(unsafe { tailscale_status_json(self.0, &mut out) }, "status_json");
        let s = unsafe { CStr::from_ptr(out) }.to_string_lossy().into_owned();
        unsafe { libc::free(out.cast()) };
        s
    }
    /// The LocalAPI's address and credential.
    fn loopback(self) -> (String, String) {
        let (mut addr, mut proxy, mut local) = ([0 as c_char; 128], [0 as c_char; 33], [0 as c_char; 33]);
        let rc = unsafe { tailscale_loopback(self.0, addr.as_mut_ptr(), addr.len(), proxy.as_mut_ptr(), local.as_mut_ptr()) };
        self.check(rc, "loopback");
        let s = |b: &[c_char]| unsafe { CStr::from_ptr(b.as_ptr()) }.to_string_lossy().into_owned();
        (s(&addr), s(&local))
    }
    fn close(self) {
        unsafe { tailscale_close(self.0) };
    }
    fn check(self, rc: c_int, what: &str) {
        if rc != 0 {
            let mut buf = [0 as c_char; 1024];
            unsafe { tailscale_errmsg(self.0, buf.as_mut_ptr(), buf.len()) };
            let msg = unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned();
            say!("tailscale_{what}: {msg}");
            std::process::exit(1);
        }
    }
}

/// curl against a LocalAPI, its credential given on stdin rather than the command line.
fn localapi(addr: &str, cred: &str, path: &str, extra: &str) -> Child {
    let mut child = Command::new("curl")
        .args(["--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("curl");
    let cfg = format!(
        "url = \"http://{addr}{path}\"\nuser = \":{cred}\"\nheader = \"Sec-Tailscale: localapi\"\nsilent\nshow-error\nno-buffer\n{extra}"
    );
    child.stdin.take().unwrap().write_all(cfg.as_bytes()).unwrap();
    child
}

fn logout(t: Ts) -> bool {
    let (addr, cred) = t.loopback();
    let out = localapi(&addr, &cred, "/localapi/v0/logout", "request = \"POST\"\nwrite-out = \"%{http_code}\"\n")
        .wait_with_output()
        .unwrap();
    let code = String::from_utf8_lossy(&out.stdout).trim().to_string();
    code.ends_with("204") || code.ends_with("200")
}

fn label(name: &str) -> String {
    name.split('.').next().unwrap_or_default().to_string()
}

#[derive(Clone)]
struct Ev {
    t: f64,
    src: &'static str,
    what: String,
}
type Log = Arc<Mutex<Vec<Ev>>>;
fn push(log: &Log, src: &'static str, what: String) {
    let t = now();
    println!("{t:8.3} [{src}] {what}");
    log.lock().unwrap().push(Ev { t, src, what });
}
/// Seconds from `after` to the first event of `src` at or after it that starts with `what`.
fn first(log: &Log, src: &str, what: &str, after: f64) -> Option<f64> {
    log.lock().unwrap().iter().find(|e| e.src == src && e.t >= after && e.what.starts_with(what)).map(|e| e.t - after)
}
fn wait_for(log: &Log, src: &str, what: &str, after: f64, secs: f64) -> Option<f64> {
    let end = Instant::now() + Duration::from_secs_f64(secs);
    while Instant::now() < end {
        if let Some(d) = first(log, src, what, after) {
            return Some(d);
        }
        thread::sleep(Duration::from_millis(50));
    }
    None
}

fn peers(status: &Value) -> HashMap<String, bool> {
    status["Peer"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(_, p)| (label(p["DNSName"].as_str().unwrap_or_default()), p["Online"].as_bool().unwrap_or(false)))
        .collect()
}

fn watch(addr: String, cred: String, log: Log, bytes: Arc<AtomicUsize>) -> Child {
    // NotifyInitialStatus (1<<14) | NotifyPeerChanges (1<<12) | NotifyPeerPatches (1<<15)
    let mut child = localapi(&addr, &cred, "/localapi/v0/watch-ipn-bus?mask=53248", "");
    let out = child.stdout.take().unwrap();
    thread::spawn(move || {
        let mut names: HashMap<i64, (String, bool)> = HashMap::new();
        for line in BufReader::new(out).lines() {
            let Ok(line) = line else { break };
            let Ok(n) = serde_json::from_str::<Value>(&line) else {
                push(&log, "watch", format!("unparsable line of {} bytes", line.len()));
                continue;
            };
            let mut keys: Vec<&str> = n.as_object().map(|o| o.keys().map(|k| k.as_str()).collect()).unwrap_or_default();
            keys.retain(|k| !matches!(*k, "Version" | "InitialStatus" | "PeersChanged" | "PeersRemoved" | "PeerChangedPatch"));
            bytes.fetch_add(line.len(), Ordering::Relaxed);
            if let Some(s) = n.get("InitialStatus") {
                for p in s["Peer"].as_object().into_iter().flatten().map(|(_, p)| p) {
                    if let Some(id) = p["NodeID"].as_i64() {
                        names.insert(id, (label(p["DNSName"].as_str().unwrap_or_default()), p["Online"].as_bool().unwrap_or(false)));
                    }
                }
                push(&log, "watch", format!("initial: {} peers ({} with a numeric NodeID), message {} bytes", peers(s).len(), names.len(), line.len()));
            }
            let changed = n["PeersChanged"].as_array().map(|a| a.len()).unwrap_or(0);
            if changed > 0 {
                push(&log, "watch", format!("message: PeersChanged with {changed} peers, {} bytes", line.len()));
            }
            for p in n["PeersChanged"].as_array().into_iter().flatten() {
                let (id, l, on) = (p["ID"].as_i64().unwrap_or(-1), label(p["Name"].as_str().unwrap_or_default()), p["Online"].as_bool().unwrap_or(false));
                match names.insert(id, (l.clone(), on)) {
                    None => push(&log, "watch", format!("add {l} online={on}")),
                    Some((_, was)) if was != on => push(&log, "watch", format!("online {l} {on}")),
                    Some(_) => {}
                }
            }
            for id in n["PeersRemoved"].as_array().into_iter().flatten() {
                let l = names.remove(&id.as_i64().unwrap_or(-1)).map(|x| x.0).unwrap_or_else(|| format!("node {id}"));
                push(&log, "watch", format!("remove {l}"));
            }
            for p in n["PeerChangedPatch"].as_array().into_iter().flatten() {
                let id = p["NodeID"].as_i64().unwrap_or(-1);
                let l = names.get(&id).map(|x| x.0.clone()).unwrap_or_else(|| format!("node {id}"));
                match p["Online"].as_bool() {
                    Some(on) => {
                        if let Some(x) = names.get_mut(&id) {
                            x.1 = on;
                        }
                        push(&log, "watch", format!("online {l} {on}"))
                    }
                    None => {
                        let f: Vec<&str> = p.as_object().map(|o| o.keys().map(|k| k.as_str()).filter(|k| *k != "NodeID").collect()).unwrap_or_default();
                        push(&log, "watch", format!("patch {l} {f:?}"))
                    }
                }
            }
            if !keys.is_empty() && changed == 0 && n.get("InitialStatus").is_none() {
                push(&log, "watch", format!("other: {keys:?}"));
            }
        }
        push(&log, "watch", "stream ended".into());
    });
    child
}

fn poll(a: Ts, log: Log, stop: Arc<AtomicBool>, times: Arc<Mutex<Vec<f64>>>) {
    thread::spawn(move || {
        let mut prev: Option<HashMap<String, bool>> = None;
        while !stop.load(Ordering::Relaxed) {
            let t = Instant::now();
            let s: Value = serde_json::from_str(&a.status()).unwrap();
            times.lock().unwrap().push(t.elapsed().as_secs_f64() * 1e3);
            let cur = peers(&s);
            if let Some(p) = &prev {
                for (l, on) in &cur {
                    match p.get(l) {
                        None => push(&log, "poll", format!("add {l} online={on}")),
                        Some(was) if was != on => push(&log, "poll", format!("online {l} {on}")),
                        _ => {}
                    }
                }
                for l in p.keys().filter(|l| !cur.contains_key(*l)) {
                    push(&log, "poll", format!("remove {l}"));
                }
            }
            prev = Some(cur);
            thread::sleep(Duration::from_millis(250));
        }
    });
}

fn cpu_ms() -> f64 {
    let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut ru) };
    let tv = |t: libc::timeval| t.tv_sec as f64 * 1e3 + t.tv_usec as f64 / 1e3;
    tv(ru.ru_utime) + tv(ru.ru_stime)
}

fn pct(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let r = v[((v.len() as f64 - 1.0) * p).round() as usize];
    (r * 100.0).round() / 100.0
}

fn main() {
    T0.set(Instant::now()).unwrap();
    let work = std::env::args().nth(1).expect("usage: peerprobe <workdir>");
    let key = std::fs::read_to_string(std::env::var("SANDHI_EXP_KEY").expect("SANDHI_EXP_KEY")).unwrap();
    let key = key.trim();
    let tag = std::process::id() % 10000;
    let (ha, hb1, hb2) = (format!("sandhi-exp-a{tag}"), format!("sandhi-exp-b1x{tag}"), format!("sandhi-exp-b2x{tag}"));
    let mut r = serde_json::Map::new();

    say!("A {ha} joining");
    let a = Ts::new(&format!("{work}/a"), &ha, Some(key));
    a.up();
    let s: Value = serde_json::from_str(&a.status()).unwrap();
    say!(
        "A up as {} on {}; {} peers",
        s["Self"]["DNSName"].as_str().unwrap_or_default(),
        s["CurrentTailnet"]["MagicDNSSuffix"].as_str().unwrap_or_default(),
        peers(&s).len()
    );
    if let Some(p) = s["Peer"].as_object().and_then(|o| o.values().next()) {
        let mut f: Vec<&String> = p.as_object().unwrap().keys().collect();
        f.sort();
        say!("a peer's fields: {f:?}");
    }

    // M1: status_json's cost, A otherwise idle.
    let (mut ms, c0) = (Vec::new(), cpu_ms());
    let mut bytes = 0;
    for _ in 0..50 {
        let t = Instant::now();
        bytes = a.status().len();
        ms.push(t.elapsed().as_secs_f64() * 1e3);
    }
    let cpu = (cpu_ms() - c0) / 50.0;
    r.insert("peers".into(), json!(peers(&s).len()));
    r.insert("status_bytes".into(), json!(bytes));
    r.insert("status_ms_p50".into(), json!(pct(&mut ms, 0.5)));
    r.insert("status_ms_p95".into(), json!(pct(&mut ms, 0.95)));
    r.insert("status_cpu_ms".into(), json!((cpu * 100.0).round() / 100.0));
    say!("status_json x50: {bytes} bytes, p50 {} ms, p95 {} ms, {cpu:.2} ms CPU per call", r["status_ms_p50"], r["status_ms_p95"]);

    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let (addr, cred) = a.loopback();
    say!("A's LocalAPI on {addr}");
    let wbytes = Arc::new(AtomicUsize::new(0));
    let mut w = watch(addr, cred, log.clone(), wbytes.clone());
    r.insert("watch_initial_s".into(), json!(wait_for(&log, "watch", "initial", 0.0, 10.0)));
    let stop = Arc::new(AtomicBool::new(false));
    let times = Arc::new(Mutex::new(Vec::new()));
    poll(a, log.clone(), stop.clone(), times.clone());
    thread::sleep(Duration::from_secs(2));

    let seen = |k: &str, what: &str, at: f64, secs: f64, r: &mut serde_json::Map<String, Value>| {
        let end = Instant::now() + Duration::from_secs_f64(secs);
        while Instant::now() < end && !["watch", "poll"].iter().all(|s| first(&log, s, what, at).is_some()) {
            thread::sleep(Duration::from_millis(50));
        }
        for src in ["watch", "poll"] {
            let d = first(&log, src, what, at).map(|d| (d * 1000.0).round() / 1000.0);
            say!("{k} seen by {src}: {d:?} s after the step began");
            r.insert(format!("{k}_{src}_s"), json!(d));
        }
    };

    let t = now();
    say!("B1 {hb1} joining");
    let b1 = Ts::new(&format!("{work}/b1"), &hb1, Some(key));
    b1.up();
    say!("B1 up, {:.3} s after it began", now() - t);
    seen("join", &format!("add {hb1}"), t, 30.0, &mut r);
    thread::sleep(Duration::from_secs(3));
    let t = now();
    say!("B1 logging out");
    say!("B1 logout ok={}", logout(b1));
    seen("logout_offline", &format!("online {hb1} false"), t, 60.0, &mut r);
    seen("logout_gone", &format!("remove {hb1}"), t, 240.0, &mut r);
    b1.close();

    let t = now();
    say!("B2 {hb2} joining");
    let b2 = Ts::new(&format!("{work}/b2"), &hb2, Some(key));
    b2.up();
    say!("B2 up, {:.3} s after it began", now() - t);
    seen("join2", &format!("add {hb2}"), t, 30.0, &mut r);
    thread::sleep(Duration::from_secs(3));
    let t = now();
    b2.close();
    say!("B2 closed, no logout");
    seen("close_offline", &format!("online {hb2} false"), t, 120.0, &mut r);
    seen("close_gone", &format!("remove {hb2}"), t, 240.0, &mut r);
    thread::sleep(Duration::from_secs(2));

    stop.store(true, Ordering::Relaxed);
    let mut pt = times.lock().unwrap().clone();
    r.insert("polls".into(), json!(pt.len()));
    r.insert("poll_ms_p50".into(), json!(pct(&mut pt, 0.5)));
    r.insert("poll_ms_p95".into(), json!(pct(&mut pt, 0.95)));
    r.insert("watch_bytes".into(), json!(wbytes.load(Ordering::Relaxed)));
    r.insert("poll_bytes".into(), json!(pt.len() * bytes));
    say!("A logout ok={}", logout(a));
    let _ = w.kill();
    a.close();
    println!("===RESULT=== {}", Value::Object(r));
}
