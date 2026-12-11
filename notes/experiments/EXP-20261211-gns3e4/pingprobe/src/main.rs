//! EXP-20261211-gns3e4: can a dutavas ping a peer through tsnet's LocalAPI ping
//! (`POST /localapi/v0/ping?ip=&type=&size=0`, reached through `tailscale_loopback`), by
//! disco, TSMP and ICMP, and how fast does an online peer answer and an offline one fail?
//!
//! `pingprobe <workdir>`, with `SANDHI_EXP_KEY` naming the auth key file (read, never
//! printed). One ephemeral identity on the key's tailnet, its state under `<workdir>`. The
//! targets are picked from its peer list: an online peer that is not a sandhi identity (a
//! machine's tailscaled), an online `sandhi-*` peer (a tsnet node), and an offline peer.
//! For each target and type, five pings one after another, each given 10 s; for each, the
//! wall time, LocalAPI's `LatencySeconds` and `Err`, and the path (direct endpoint or DERP).
//! It logs out at the end. Every ping is printed; one `===RESULT===` line last.
use std::ffi::{CStr, CString, c_char, c_int};
use std::fs::File;
use std::io::Write;
use std::os::fd::IntoRawFd;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::Instant;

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

/// A POST to the LocalAPI through curl, its credential on stdin rather than the command
/// line: (HTTP status, body), or the curl error.
fn post(addr: &str, cred: &str, path: &str, secs: u32) -> (String, String) {
    let mut child = Command::new("curl")
        .args(["--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("curl");
    let cfg = format!(
        "url = \"http://{addr}{path}\"\nuser = \":{cred}\"\nheader = \"Sec-Tailscale: localapi\"\nrequest = \"POST\"\nsilent\nshow-error\nmax-time = {secs}\nwrite-out = \"\\n%{{http_code}}\"\n"
    );
    child.stdin.take().unwrap().write_all(cfg.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let (body, code) = text.rsplit_once('\n').unwrap_or(("", &text));
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    (code.to_string(), if body.is_empty() { err } else { body.to_string() })
}

fn label(name: &str) -> String {
    name.split('.').next().unwrap_or_default().to_string()
}

fn pct(v: &mut [f64], p: f64) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    Some((v[((v.len() - 1) as f64 * p).round() as usize] * 1e3).round() / 1e3)
}

fn main() {
    T0.set(Instant::now()).unwrap();
    let work = std::env::args().nth(1).expect("usage: pingprobe <workdir>");
    let key = std::fs::read_to_string(std::env::var("SANDHI_EXP_KEY").expect("SANDHI_EXP_KEY")).unwrap();
    let host = format!("sandhi-exp-ping{}", std::process::id() % 10000);
    say!("{host} joining");
    let t = Ts::new(&format!("{work}/a"), &host, key.trim());
    t.up();
    let s = t.status();
    say!("up as {} on {}", s["Self"]["DNSName"].as_str().unwrap_or_default(), s["CurrentTailnet"]["MagicDNSSuffix"].as_str().unwrap_or_default());

    let peers: Vec<&Value> = s["Peer"].as_object().map(|o| o.values().collect()).unwrap_or_default();
    let name = |p: &Value| label(p["DNSName"].as_str().unwrap_or_default());
    let online = |p: &Value| p["Online"].as_bool().unwrap_or(false);
    let sandhi = |p: &Value| name(p).starts_with("sandhi-");
    let pick = |kind: &str, f: &dyn Fn(&Value) -> bool| {
        let mut c: Vec<&Value> = peers.iter().copied().filter(|p| !name(p).starts_with("sandhi-exp") && f(p)).collect();
        c.sort_by_key(|p| name(p));
        c.first().map(|p| (kind.to_string(), name(p), p["TailscaleIPs"][0].as_str().unwrap_or_default().to_string()))
    };
    let targets: Vec<(String, String, String)> = [
        pick("tailscaled", &|p| online(p) && !sandhi(p)),
        pick("tsnet", &|p| online(p) && sandhi(p)),
        pick("offline", &|p| !online(p)),
    ]
    .into_iter()
    .flatten()
    .collect();
    for (k, n, ip) in &targets {
        say!("target {k}: {n} {ip}");
    }

    let (addr, cred) = t.loopback();
    let mut r = serde_json::Map::new();
    for (kind, n, ip) in &targets {
        for ty in ["disco", "TSMP", "ICMP"] {
            let (mut ok, mut lat, mut wall) = (0, Vec::new(), Vec::new());
            for i in 1..=5 {
                let t0 = Instant::now();
                let (code, body) = post(&addr, &cred, &format!("/localapi/v0/ping?ip={ip}&type={ty}&size=0"), 10);
                let w = t0.elapsed().as_secs_f64();
                let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                let err = v["Err"].as_str().unwrap_or_default();
                let path = match (v["Endpoint"].as_str(), v["DERPRegionCode"].as_str()) {
                    (Some(e), _) if !e.is_empty() => format!("direct {e}"),
                    (_, Some(d)) if !d.is_empty() => format!("derp {d}"),
                    _ => "-".into(),
                };
                let l = v["LatencySeconds"].as_f64();
                if code == "200" && err.is_empty() && l.is_some() {
                    ok += 1;
                    lat.push(l.unwrap() * 1e3);
                }
                wall.push(w);
                let shown = if v.is_null() { body.chars().take(160).collect::<String>() } else { format!("err={err:?} latency_ms={:?} path={path}", l.map(|l| (l * 1e6).round() / 1e3)) };
                say!("{kind} {n} {ty} #{i}: http {code} in {w:.3} s, {shown}");
            }
            let key = format!("{kind}_{ty}");
            r.insert(format!("{key}_ok"), json!(ok));
            r.insert(format!("{key}_ms_p50"), json!(pct(&mut lat, 0.5)));
            r.insert(format!("{key}_wall_s_max"), json!(wall.iter().cloned().fold(0.0, f64::max)));
        }
    }

    let (code, _) = post(&addr, &cred, "/localapi/v0/logout", 10);
    say!("logout: http {code}");
    t.close();
    println!("===RESULT=== {}", Value::Object(r));
}
