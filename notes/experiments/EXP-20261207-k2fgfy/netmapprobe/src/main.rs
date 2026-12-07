//! EXP-20261207-k2fgfy: after a tsnet start from saved state, what in
//! `tailscale_status_json` tells a peer list not yet known from a tailnet without the peer?
//!
//! `netmapprobe <workdir> <round>`, with `SANDHI_EXP_KEY` naming the auth key file
//! (read, never printed). One ephemeral identity, its state in `<workdir>/id`, one round per
//! process: round 0 joins with the key, later rounds start from its state with no key. A
//! round polls `status_json` every 50 ms for 20 s from just before `tailscale_up`, printing
//! a line whenever the fields below change, and the top-level and `Self` keys once, then
//! exits without `tailscale_close`, as a killed daemon would: closing an ephemeral identity
//! logs it out (RUN-20261207-k31pyh). The identity is left offline for the control plane
//! to delete. One `ROUND` line last.
use std::ffi::{CStr, CString, c_char, c_int};
use std::fs::File;
use std::os::fd::IntoRawFd;
use std::sync::OnceLock;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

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
        let log = File::options().create(true).append(true).open(format!("{dir}.tsnet.log")).unwrap().into_raw_fd();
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
    fn up(self) -> bool {
        unsafe { tailscale_up(self.0) == 0 }
    }
    fn status(self) -> Option<Value> {
        let mut out: *mut c_char = std::ptr::null_mut();
        if unsafe { tailscale_status_json(self.0, &mut out) } != 0 {
            return None;
        }
        let s = unsafe { CStr::from_ptr(out) }.to_string_lossy().into_owned();
        unsafe { libc::free(out.cast()) };
        serde_json::from_str(&s).ok()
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

/// The fields watched, as one line.
fn fields(s: &Value) -> String {
    let peer = match &s["Peer"] {
        Value::Null => "null".to_string(),
        Value::Object(m) => format!("{}", m.len()),
        other => format!("{other}"),
    };
    format!(
        "BackendState={} Peer={peer} Self.InNetworkMap={} Self.Online={} Self.DNSName={} Health={} CurrentTailnet={}",
        s["BackendState"],
        s["Self"]["InNetworkMap"],
        s["Self"]["Online"],
        s["Self"]["DNSName"],
        s["Health"].as_array().map_or(0, |a| a.len()),
        !s["CurrentTailnet"].is_null(),
    )
}

fn keys(v: &Value) -> String {
    v.as_object().map(|m| m.keys().cloned().collect::<Vec<_>>().join(",")).unwrap_or_default()
}

struct Round {
    up_s: f64,
    peers_s: Option<f64>,
    /// When `Self.InNetworkMap` was first true, and whether it was ever true with no peers.
    inmap_s: Option<f64>,
    inmap_without_peers: bool,
    /// The same for `Peer` being non-null.
    nonnull_s: Option<f64>,
    nonnull_without_peers: bool,
}

fn round(n: usize, dir: &str, host: &str, key: Option<&str>) -> Option<Round> {
    say!("== round {n}: {}", if key.is_some() { "a fresh join with the key" } else { "a start from saved state, no key" });
    let t = Ts::new(dir, host, key);
    let start = Instant::now();
    let since = || start.elapsed().as_secs_f64();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let ok = t.up();
        let _ = tx.send(ok);
    });
    let mut r = Round { up_s: f64::NAN, peers_s: None, inmap_s: None, inmap_without_peers: false, nonnull_s: None, nonnull_without_peers: false };
    let mut last = String::new();
    let mut keys_shown = false;
    while start.elapsed() < Duration::from_secs(20) {
        if r.up_s.is_nan() {
            if let Ok(ok) = rx.try_recv() {
                r.up_s = since();
                say!("[{:6.3}] tailscale_up returned {}", r.up_s, if ok { "ok" } else { "an error" });
                if !ok {
                    t.close();
                    return None;
                }
            }
        }
        if let Some(s) = t.status() {
            let peers = s["Peer"].as_object().map_or(0, |m| m.len());
            if peers > 0 && r.peers_s.is_none() {
                r.peers_s = Some(since());
            }
            if s["Self"]["InNetworkMap"] == Value::Bool(true) {
                r.inmap_s.get_or_insert(since());
                r.inmap_without_peers |= peers == 0;
            }
            if !s["Peer"].is_null() {
                r.nonnull_s.get_or_insert(since());
                r.nonnull_without_peers |= peers == 0;
            }
            let f = fields(&s);
            if f != last {
                say!("[{:6.3}] {f}", since());
                last = f;
            }
            if !keys_shown && peers > 0 {
                say!("top-level keys: {}", keys(&s));
                say!("Self keys: {}", keys(&s["Self"]));
                keys_shown = true;
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    Some(r)
}

fn main() {
    T0.set(Instant::now()).unwrap();
    let args: Vec<String> = std::env::args().collect();
    let (work, n): (&str, usize) = (&args[1], args[2].parse().expect("netmapprobe <workdir> <round>"));
    let key = (n == 0).then(|| {
        let file = std::env::var("SANDHI_EXP_KEY").expect("SANDHI_EXP_KEY");
        std::fs::read_to_string(file).expect("the auth key file").trim().to_string()
    });
    let dir = format!("{work}/id");
    let host_file = format!("{work}/hostname");
    if n == 0 {
        std::fs::create_dir_all(work).unwrap();
        std::fs::write(&host_file, format!("sandhi-exp-nm{}", std::process::id())).unwrap();
    }
    let host = std::fs::read_to_string(&host_file).unwrap();
    say!("identity {host}, ephemeral, on the key's tailnet");
    let Some(r) = round(n, &dir, &host, key.as_deref()) else {
        println!("ROUND {n} up_failed");
        std::process::exit(1);
    };
    let f = |x: Option<f64>| x.map_or("none".to_string(), |v| format!("{v:.3}"));
    println!(
        "ROUND r{n}_up_s={:.3} r{n}_peers_s={} r{n}_inmap_s={} r{n}_inmap_without_peers={} r{n}_nonnull_s={} r{n}_nonnull_without_peers={}",
        r.up_s,
        f(r.peers_s),
        f(r.inmap_s),
        r.inmap_without_peers,
        f(r.nonnull_s),
        r.nonnull_without_peers
    );
    std::process::exit(0);
}
