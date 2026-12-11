//! EXP-20261211-jcg5xs: what does a dutavas know about each peer's path and traffic? Are
//! `CurAddr`, `Relay`, `PeerRelay`, `RxBytes`, `TxBytes` and `LastHandshake` in tsnet's
//! status filled in and kept current, and what does a disco ping say about the path?
//!
//! `pathprobe <workdir>`, with `SANDHI_EXP_KEY` naming the auth key file (read, never
//! printed). One ephemeral identity on the key's tailnet, its state under `<workdir>`. Up to
//! four online peers are picked: a machine's tailscaled first, then `sandhi-*` peers. The
//! status's path and traffic fields of each are printed at five points:
//! 1. just after the join, nothing sent yet;
//! 2. after three disco pings to each (the first ping's whole answer printed);
//! 3. after a TCP connection to each one's port 22, its first bytes read;
//! 4. 30 s later, idle;
//! 5. after three more disco pings each.
//! It logs out at the end. One `===RESULT===` line last.
use std::ffi::{CStr, CString, c_char, c_int};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{FromRawFd, IntoRawFd, OwnedFd};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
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
    fn tailscale_dial(sd: c_int, network: *const c_char, addr: *const c_char, out: *mut c_int) -> c_int;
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
    fn new(dir: &str, host: &str, key: &str) -> Ts {
        std::fs::create_dir_all(dir).unwrap();
        let log = File::create(format!("{dir}.tsnet.log")).unwrap().into_raw_fd();
        let c = |s: &str| CString::new(s).unwrap();
        let t = Ts(unsafe { tailscale_new() });
        unsafe {
            t.check(tailscale_set_dir(t.0, c(dir).as_ptr()), "set_dir");
            t.check(tailscale_set_hostname(t.0, c(host).as_ptr()), "set_hostname");
            t.check(tailscale_set_authkey(t.0, c(key).as_ptr()), "set_authkey");
            t.check(tailscale_set_ephemeral(t.0, 1), "set_ephemeral");
            t.check(tailscale_set_logfd(t.0, log), "set_logfd");
        }
        t
    }
    fn up(self) {
        self.check(unsafe { tailscale_up(self.0) }, "up");
    }
    fn status(self) -> Value {
        let mut out: *mut c_char = std::ptr::null_mut();
        self.check(unsafe { tailscale_status_json(self.0, &mut out) }, "status_json");
        let s = unsafe { CStr::from_ptr(out) }.to_string_lossy().into_owned();
        unsafe { libc::free(out.cast()) };
        serde_json::from_str(&s).unwrap()
    }
    fn loopback(self) -> (String, String) {
        let (mut addr, mut proxy, mut local) = ([0 as c_char; 128], [0 as c_char; 33], [0 as c_char; 33]);
        let rc = unsafe { tailscale_loopback(self.0, addr.as_mut_ptr(), addr.len(), proxy.as_mut_ptr(), local.as_mut_ptr()) };
        self.check(rc, "loopback");
        let s = |b: &[c_char]| unsafe { CStr::from_ptr(b.as_ptr()) }.to_string_lossy().into_owned();
        (s(&addr), s(&local))
    }
    /// The first bytes from `addr` over TCP, or what went wrong.
    fn first_bytes(self, addr: &str) -> String {
        let mut fd = -1;
        let c = |s: &str| CString::new(s).unwrap();
        if unsafe { tailscale_dial(self.0, c("tcp").as_ptr(), c(addr).as_ptr(), &mut fd) } != 0 {
            return "dial failed".into();
        }
        let s = std::os::unix::net::UnixStream::from(unsafe { OwnedFd::from_raw_fd(fd) });
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut buf = [0u8; 64];
        match (&s).read(&mut buf) {
            Ok(n) => String::from_utf8_lossy(&buf[..n]).trim().chars().take(24).collect(),
            Err(e) => format!("read: {e}"),
        }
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

/// A POST to the LocalAPI through curl, its credential on stdin: the body.
fn post(addr: &str, cred: &str, path: &str) -> String {
    let mut child = Command::new("curl")
        .args(["--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("curl");
    let cfg = format!(
        "url = \"http://{addr}{path}\"\nuser = \":{cred}\"\nheader = \"Sec-Tailscale: localapi\"\nrequest = \"POST\"\nsilent\nshow-error\nmax-time = 10\n"
    );
    child.stdin.take().unwrap().write_all(cfg.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

fn label(name: &str) -> String {
    name.split('.').next().unwrap_or_default().to_string()
}

const FIELDS: [&str; 12] = [
    "Online", "Active", "InEngine", "CurAddr", "Relay", "PeerRelay", "RxBytes", "TxBytes", "LastHandshake", "LastWrite",
    "LastSeen", "OS",
];

fn by_name<'a>(s: &'a Value, name: &str) -> Option<&'a Value> {
    s["Peer"].as_object()?.values().find(|p| label(p["DNSName"].as_str().unwrap_or_default()) == name)
}

/// Prints each target's fields; returns (name, CurAddr, Relay, RxBytes, TxBytes) for the result.
fn snapshot(t: Ts, when: &str, targets: &[(String, String)]) -> Vec<Value> {
    let s = t.status();
    say!("== {when}");
    let mut out = Vec::new();
    for (n, _) in targets {
        let Some(p) = by_name(&s, n) else {
            say!("  {n}: not in the status");
            continue;
        };
        let f: serde_json::Map<String, Value> = FIELDS.iter().map(|k| (k.to_string(), p[*k].clone())).collect();
        say!("  {n}: {}", Value::Object(f));
        out.push(json!({"peer": n, "when": when, "CurAddr": p["CurAddr"], "Relay": p["Relay"], "PeerRelay": p["PeerRelay"], "RxBytes": p["RxBytes"], "TxBytes": p["TxBytes"], "LastHandshake": p["LastHandshake"]}));
    }
    out
}

fn pings(addr: &str, cred: &str, targets: &[(String, String)], round: &str) {
    for (n, ip) in targets {
        for i in 1..=3 {
            let t0 = Instant::now();
            let body = post(addr, cred, &format!("/localapi/v0/ping?ip={ip}&type=disco&size=0"));
            let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            if i == 1 && round == "first" {
                say!("  {n} disco #1 whole answer: {}", body.trim());
            }
            say!(
                "  {n} disco #{i}: {:.3} s, latency {:?} ms, endpoint {:?}, derp {:?}, peer relay {:?}, err {:?}",
                t0.elapsed().as_secs_f64(),
                v["LatencySeconds"].as_f64().map(|l| (l * 1e6).round() / 1e3),
                v["Endpoint"].as_str().unwrap_or_default(),
                v["DERPRegionCode"].as_str().unwrap_or_default(),
                v["PeerRelay"].as_str().unwrap_or_default(),
                v["Err"].as_str().unwrap_or_default()
            );
        }
    }
}

fn main() {
    T0.set(Instant::now()).unwrap();
    let work = std::env::args().nth(1).expect("usage: pathprobe <workdir>");
    let key = std::fs::read_to_string(std::env::var("SANDHI_EXP_KEY").expect("SANDHI_EXP_KEY")).unwrap();
    let host = format!("sandhi-exp-path{}", std::process::id() % 10000);
    say!("{host} joining");
    let t = Ts::new(&format!("{work}/a"), &host, key.trim());
    t.up();
    let s = t.status();
    say!("up as {}", s["Self"]["DNSName"].as_str().unwrap_or_default());
    let mut online: Vec<(String, String, bool)> = s["Peer"]
        .as_object()
        .into_iter()
        .flat_map(|o| o.values())
        .filter(|p| p["Online"].as_bool().unwrap_or(false))
        .map(|p| {
            let n = label(p["DNSName"].as_str().unwrap_or_default());
            (n.clone(), p["TailscaleIPs"][0].as_str().unwrap_or_default().to_string(), n.starts_with("sandhi-"))
        })
        .filter(|(n, _, _)| !n.starts_with("sandhi-exp"))
        .collect();
    online.sort_by_key(|(n, _, s)| (*s, n.clone()));
    let mut targets: Vec<(String, String)> = online.iter().filter(|(_, _, s)| !s).take(1).map(|(n, ip, _)| (n.clone(), ip.clone())).collect();
    targets.extend(online.iter().filter(|(_, _, s)| *s).take(3).map(|(n, ip, _)| (n.clone(), ip.clone())));
    for (n, ip) in &targets {
        say!("target {n} {ip}");
    }
    let (addr, cred) = t.loopback();
    let mut all = Vec::new();
    all.extend(snapshot(t, "1 after the join", &targets));
    pings(&addr, &cred, &targets, "first");
    all.extend(snapshot(t, "2 after disco pings", &targets));
    for (n, _) in &targets {
        say!("  {n}:22 first bytes: {:?}", t.first_bytes(&format!("{n}:22")));
    }
    all.extend(snapshot(t, "3 after a TCP connection", &targets));
    std::thread::sleep(Duration::from_secs(30));
    all.extend(snapshot(t, "4 30 s later", &targets));
    pings(&addr, &cred, &targets, "again");
    all.extend(snapshot(t, "5 after more pings", &targets));
    let out = post(&addr, &cred, "/localapi/v0/logout");
    say!("logout: {:?}", out.trim());
    t.close();
    println!("===RESULT=== {}", json!({ "snapshots": all }));
}
