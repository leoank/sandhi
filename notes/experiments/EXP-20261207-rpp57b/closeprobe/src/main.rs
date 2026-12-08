//! EXP-20261207-rpp57b: does `tailscale_close` end a hung `tailscale_up`, so one backend can
//! start again from the same state in the same process?
//!
//! `closeprobe <workdir>`, with `SANDHI_EXP_KEY` naming the auth key file (read, never
//! printed). Linked against the flake's libtailscale (netmap cache off).
//! - A, a hang made on purpose: an ephemeral identity joins and is closed, which logs it
//!   out; a new instance on its state then waits in `tailscale_up` for a login. After 5 s
//!   it is closed: how long `tailscale_close` takes, and whether `tailscale_up` returns.
//! - B, the hang seen in EXP-20261207-rc4pn4: one non-ephemeral identity, restarted in this
//!   process up to 25 times (close, then a new instance on the same state). A start whose
//!   `tailscale_up` has not returned in 15 s is taken as hung: it is closed as in A, and a
//!   new instance started on the same state; does that one come up within 15 s? Stops after
//!   two hangs. The identity is closed at the end and stays on the tailnet, offline.
//! Every step is printed with its time; one `===RESULT===` line last.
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
    fn new(dir: &str, host: &str, key: Option<&str>, ephemeral: bool) -> Ts {
        std::fs::create_dir_all(dir).unwrap();
        let log = File::options().create(true).append(true).open(format!("{dir}.tsnet.log")).unwrap().into_raw_fd();
        let c = |s: &str| CString::new(s).unwrap();
        let t = Ts(unsafe { tailscale_new() });
        unsafe {
            tailscale_set_dir(t.0, c(dir).as_ptr());
            tailscale_set_hostname(t.0, c(host).as_ptr());
            if let Some(k) = key {
                tailscale_set_authkey(t.0, c(k).as_ptr());
            }
            tailscale_set_ephemeral(t.0, ephemeral as c_int);
            tailscale_set_logfd(t.0, log);
        }
        t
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
    fn state(self) -> String {
        self.status().map_or("(no status)".into(), |s| format!("{} peers={}", s["BackendState"], s["Peer"].as_object().map_or(0, |m| m.len())))
    }
    /// `tailscale_up` on a thread of its own; the receiver gets its result when it returns.
    fn up(self) -> mpsc::Receiver<c_int> {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(unsafe { tailscale_up(self.0) });
        });
        rx
    }
    /// `tailscale_close` on a thread of its own, waited on for at most `limit`: how long it
    /// took, or None if it had not returned.
    fn close(self, limit: Duration) -> Option<f64> {
        let (tx, rx) = mpsc::channel();
        let t = Instant::now();
        thread::spawn(move || {
            unsafe { tailscale_close(self.0) };
            let _ = tx.send(());
        });
        rx.recv_timeout(limit).ok().map(|_| t.elapsed().as_secs_f64())
    }
}

/// Waits up to `limit` for `up` to return and the peers to be listed: (up's seconds and
/// result, peers' seconds).
fn wait(t: Ts, up: &mpsc::Receiver<c_int>, limit: Duration) -> (Option<(f64, c_int)>, Option<f64>) {
    let start = Instant::now();
    let (mut upped, mut peers) = (None, None);
    while start.elapsed() < limit && (upped.is_none() || peers.is_none()) {
        if upped.is_none()
            && let Ok(rc) = up.try_recv()
        {
            upped = Some((start.elapsed().as_secs_f64(), rc));
        }
        if peers.is_none()
            && t.status().is_some_and(|s| s["Self"]["Online"] == Value::Bool(true) && s["Peer"].as_object().is_some_and(|m| !m.is_empty()))
        {
            peers = Some(start.elapsed().as_secs_f64());
        }
        thread::sleep(Duration::from_millis(50));
    }
    (upped, peers)
}

/// After a close: does the hung `tailscale_up` return within `limit`?
fn up_after_close(up: &mpsc::Receiver<c_int>, limit: Duration) -> String {
    let t = Instant::now();
    match up.recv_timeout(limit) {
        Ok(rc) => format!("{:.3}", t.elapsed().as_secs_f64()) + &format!("(rc {rc})"),
        Err(_) => "none".into(),
    }
}

fn f(x: Option<f64>) -> String {
    x.map_or("none".into(), |v| format!("{v:.3}"))
}

fn main() {
    T0.set(Instant::now()).unwrap();
    let work = std::env::args().nth(1).expect("closeprobe <workdir>");
    let key = std::fs::read_to_string(std::env::var("SANDHI_EXP_KEY").expect("SANDHI_EXP_KEY")).expect("the key").trim().to_string();
    let pid = std::process::id();
    let mut result = Vec::new();

    say!("== A: a start waiting for a login, closed after 5 s");
    let dir_a = format!("{work}/a");
    let host_a = format!("sandhi-exp-closea{pid}");
    let a = Ts::new(&dir_a, &host_a, Some(&key), true);
    let up = a.up();
    let (upped, peers) = wait(a, &up, Duration::from_secs(30));
    say!("A joined: up {upped:?}, peers {}", f(peers));
    say!("A closed (an ephemeral identity is logged out) in {}", f(a.close(Duration::from_secs(30))));
    let a2 = Ts::new(&dir_a, &host_a, None, true);
    let up = a2.up();
    thread::sleep(Duration::from_secs(5));
    say!("A again, after 5 s: up returned {:?}, state {}", up.try_recv().ok(), a2.state());
    let closed = a2.close(Duration::from_secs(30));
    let returned = up_after_close(&up, Duration::from_secs(30));
    say!("A again closed in {}; its tailscale_up returned after the close: {returned}", f(closed));
    result.push(format!("a_close_s={} a_up_after_close_s={returned}", f(closed)));

    say!("== B: one non-ephemeral identity restarted in this process");
    let dir_b = format!("{work}/b");
    let host_b = format!("sandhi-exp-closeb{pid}");
    let mut b = Ts::new(&dir_b, &host_b, Some(&key), false);
    let mut up = b.up();
    let (upped, peers) = wait(b, &up, Duration::from_secs(30));
    say!("B joined: up {upped:?}, peers {}", f(peers));
    let (mut starts, mut hangs, mut slow) = (0, 0, Vec::new());
    for n in 1..=25 {
        let c = b.close(Duration::from_secs(30));
        if c.is_none() {
            say!("B {n}: closing a healthy instance did not return in 30 s; stopping");
            result.push("b_healthy_close_hung=true".into());
            break;
        }
        b = Ts::new(&dir_b, &host_b, None, false);
        up = b.up();
        starts += 1;
        let (upped, peers) = wait(b, &up, Duration::from_secs(15));
        if upped.is_some() && peers.is_some() {
            say!("B {n}: up {upped:?}, peers {} (previous close {})", f(peers), f(c));
            slow.push(peers.unwrap());
            continue;
        }
        hangs += 1;
        say!("B {n}: HUNG after 15 s: up {upped:?}, peers {}, state {}", f(peers), b.state());
        let closed = b.close(Duration::from_secs(30));
        let returned = up_after_close(&up, Duration::from_secs(30));
        say!("B {n}: the hung instance closed in {}; its tailscale_up returned after the close: {returned}", f(closed));
        b = Ts::new(&dir_b, &host_b, None, false);
        up = b.up();
        let (upped2, peers2) = wait(b, &up, Duration::from_secs(15));
        say!("B {n}: the start after it: up {upped2:?}, peers {}", f(peers2));
        result.push(format!(
            "b_hang{hangs}_at={n} b_hang{hangs}_close_s={} b_hang{hangs}_up_after_close_s={returned} b_hang{hangs}_restart_peers_s={}",
            f(closed),
            f(peers2)
        ));
        if hangs == 2 {
            break;
        }
    }
    say!("B closed at the end in {}", f(b.close(Duration::from_secs(30))));
    slow.sort_by(f64::total_cmp);
    result.push(format!(
        "b_starts={starts} b_hangs={hangs} b_peers_s_median={} b_peers_s_max={}",
        f(slow.get(slow.len() / 2).copied()),
        f(slow.last().copied())
    ));
    println!("===RESULT=== {}", result.join(" "));
    std::process::exit(0);
}
