//! EXP-20261211-bk7d7h: with sandhi's datagram socketpair patched into libtailscale for
//! `udp`, are boundaries kept both ways, and is a closed connection noticed? The probe of
//! EXP-20261211-b9nsnw with larger datagrams, round trips timed to the first reply, and the
//! close: B and then A close their ends, and the tsnet logs are searched for the patch's
//! `libtailscale.udp: closed` line. `udpprobe <workdir>`, with `SANDHI_EXP_KEY` naming the auth key
//! file (read, never printed). Two ephemeral identities in this process, A and B, on leoank.
//! - A listens with `tailscale_listen(A, "udp", ":7000")` and accepts; B dials
//!   `tailscale_dial(B, "udp", "<A's IPv4>:7000")`. Each call's result is printed.
//! - B writes eight datagrams back to back, sizes 10 to 8000, each filled with its own byte;
//!   A reads for 2 s and prints every read's size and the fill bytes it holds. A read holding
//!   two fills means boundaries were lost on the way in.
//! - A writes two 300-byte datagrams back to back; B reads as A did: boundaries on the way back.
//! - Twenty one-byte round trips from B, echoed by A: the times.
//! - B dials udp to a port nobody listens on, and writes: what happens.
//! Every step is printed with its time; one `===RESULT===` line last.
use std::ffi::{CStr, CString, c_char, c_int};
use std::fs::File;
use std::os::fd::IntoRawFd;
use std::sync::OnceLock;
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
    fn tailscale_getips(sd: c_int, buf: *mut c_char, len: usize) -> c_int;
    fn tailscale_listen(sd: c_int, network: *const c_char, addr: *const c_char, out: *mut c_int) -> c_int;
    fn tailscale_accept(ln: c_int, out: *mut c_int) -> c_int;
    fn tailscale_dial(sd: c_int, network: *const c_char, addr: *const c_char, out: *mut c_int) -> c_int;
    fn tailscale_errmsg(sd: c_int, buf: *mut c_char, len: usize) -> c_int;
}

static T0: OnceLock<Instant> = OnceLock::new();
macro_rules! say {
    ($($a:tt)*) => {{ println!("{:8.3} {}", T0.get().unwrap().elapsed().as_secs_f64(), format!($($a)*)); }};
}

fn c(s: &str) -> CString {
    CString::new(s).unwrap()
}

fn errmsg(sd: c_int) -> String {
    let mut buf = [0 as c_char; 512];
    unsafe { tailscale_errmsg(sd, buf.as_mut_ptr(), buf.len()) };
    unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned()
}

fn node(work: &str, name: &str, key: &str) -> c_int {
    let dir = format!("{work}/{name}");
    std::fs::create_dir_all(&dir).unwrap();
    let log = File::create(format!("{dir}.tsnet.log")).unwrap().into_raw_fd();
    let sd = unsafe { tailscale_new() };
    unsafe {
        tailscale_set_dir(sd, c(&dir).as_ptr());
        tailscale_set_hostname(sd, c(name).as_ptr());
        tailscale_set_authkey(sd, c(key).as_ptr());
        tailscale_set_ephemeral(sd, 1);
        tailscale_set_logfd(sd, log);
    }
    sd
}

fn online(sd: c_int) -> bool {
    let mut out: *mut c_char = std::ptr::null_mut();
    if unsafe { tailscale_status_json(sd, &mut out) } != 0 {
        return false;
    }
    let s = unsafe { CStr::from_ptr(out) }.to_string_lossy().into_owned();
    unsafe { libc::free(out.cast()) };
    serde_json::from_str::<Value>(&s).is_ok_and(|v| v["Self"]["Online"] == Value::Bool(true))
}

fn ipv4(sd: c_int) -> String {
    let mut buf = [0 as c_char; 256];
    unsafe { tailscale_getips(sd, buf.as_mut_ptr(), buf.len()) };
    let s = unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned();
    s.split(',').find(|a| a.contains('.')).unwrap_or_default().to_string()
}

fn write(fd: c_int, b: &[u8]) -> isize {
    unsafe { libc::write(fd, b.as_ptr().cast(), b.len()) }
}

/// Reads from `fd` for `span`: each read's size and the distinct fill bytes in it.
fn reads(fd: c_int, span: Duration) -> Vec<(usize, Vec<u8>)> {
    let start = Instant::now();
    let mut got = Vec::new();
    let mut buf = vec![0u8; 65536];
    while start.elapsed() < span {
        let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        if unsafe { libc::poll(&mut p, 1, 100) } <= 0 {
            continue;
        }
        let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n <= 0 {
            break;
        }
        let mut fills: Vec<u8> = buf[..n as usize].to_vec();
        fills.dedup();
        got.push((n as usize, fills));
    }
    got
}

fn main() {
    T0.set(Instant::now()).unwrap();
    let work = std::env::args().nth(1).expect("udpprobe <workdir>");
    let key = std::fs::read_to_string(std::env::var("SANDHI_EXP_KEY").expect("SANDHI_EXP_KEY")).expect("the key").trim().to_string();
    let pid = std::process::id();
    let mut result = Vec::new();

    let (a, b) = (node(&work, &format!("sandhi-exp-udpa{pid}"), &key), node(&work, &format!("sandhi-exp-udpb{pid}"), &key));
    let ups: Vec<_> = [a, b].into_iter().map(|sd| thread::spawn(move || unsafe { tailscale_up(sd) })).collect();
    for u in ups {
        say!("up: {}", u.join().unwrap());
    }
    let start = Instant::now();
    while !(online(a) && online(b)) && start.elapsed() < Duration::from_secs(60) {
        thread::sleep(Duration::from_millis(100));
    }
    let ip = ipv4(a);
    say!("both online: {} {}; A is {ip}", online(a), online(b));

    let mut ln = -1;
    let rc = unsafe { tailscale_listen(a, c("udp").as_ptr(), c(":7000").as_ptr(), &mut ln) };
    say!("A listen udp :7000 -> {rc} {}", if rc != 0 { errmsg(a) } else { String::new() });
    result.push(format!("listen={rc}"));
    let accepting = thread::spawn(move || {
        let mut conn = -1;
        let rc = if ln >= 0 { unsafe { tailscale_accept(ln, &mut conn) } } else { -1 };
        (rc, conn)
    });

    let mut bc = -1;
    let rc = unsafe { tailscale_dial(b, c("udp").as_ptr(), c(&format!("{ip}:7000")).as_ptr(), &mut bc) };
    say!("B dial udp {ip}:7000 -> {rc} {}", if rc != 0 { errmsg(b) } else { String::new() });
    result.push(format!("dial={rc}"));
    if rc != 0 {
        println!("===RESULT=== {}", result.join(" "));
        unsafe { tailscale_close(a); tailscale_close(b) };
        std::process::exit(0);
    }

    // B to A: eight datagrams back to back. A accepts on the first.
    let sizes = [10usize, 100, 500, 1000, 1200, 1400, 2000, 8000, 30000, 60000];
    for (k, &n) in sizes.iter().enumerate() {
        let w = write(bc, &vec![b'a' + k as u8; n]);
        say!("B wrote {n} -> {w}");
    }
    let (arc, ac) = accepting.join().unwrap();
    say!("A accept -> {arc} conn {ac}");
    result.push(format!("accept={arc}"));
    if arc != 0 {
        println!("===RESULT=== {}", result.join(" "));
        std::process::exit(0);
    }
    let got = reads(ac, Duration::from_secs(2));
    for (n, f) in &got {
        say!("A read {n} bytes, fills {:?}", String::from_utf8_lossy(f));
    }
    let total: usize = got.iter().map(|g| g.0).sum();
    let merged_in = got.iter().any(|g| g.1.len() > 1);
    let exact = got.iter().map(|g| g.0).collect::<Vec<_>>() == sizes;
    result.push(format!("in_sent={} in_reads={} in_bytes={total} in_merged={merged_in} in_exact={exact}", sizes.len(), got.len()));

    // A to B: two datagrams back to back.
    say!("A wrote 300 -> {}", write(ac, &[b'x'; 300]));
    say!("A wrote 300 -> {}", write(ac, &[b'y'; 300]));
    say!("A wrote 9000 -> {}", write(ac, &[b'z'; 9000]));
    let got = reads(bc, Duration::from_secs(2));
    for (n, f) in &got {
        say!("B read {n} bytes, fills {:?}", String::from_utf8_lossy(f));
    }
    result.push(format!(
        "out_reads={} out_merged={} out_exact={}",
        got.len(),
        got.iter().any(|g| g.1.len() > 1),
        got.iter().map(|g| g.0).collect::<Vec<_>>() == [300, 300, 9000]
    ));

    // Round trips: B sends one byte, A echoes it.
    let echo = thread::spawn(move || {
        let mut buf = [0u8; 64];
        for _ in 0..20 {
            let n = unsafe { libc::read(ac, buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                return;
            }
            write(ac, &buf[..n as usize]);
        }
    });
    let mut rtts = Vec::new();
    for _ in 0..20 {
        let t = Instant::now();
        write(bc, b"p");
        let mut p = libc::pollfd { fd: bc, events: libc::POLLIN, revents: 0 };
        let mut buf = [0u8; 64];
        let back = unsafe { libc::poll(&mut p, 1, 2000) } > 0 && unsafe { libc::read(bc, buf.as_mut_ptr().cast(), buf.len()) } == 1;
        rtts.push(if back { t.elapsed().as_secs_f64() * 1000.0 } else { f64::NAN });
    }
    let _ = echo.join();
    say!("round trips (ms): {:?}", rtts.iter().map(|r| format!("{r:.1}")).collect::<Vec<_>>());
    let mut ok: Vec<f64> = rtts.iter().copied().filter(|r| r.is_finite()).collect();
    ok.sort_by(f64::total_cmp);
    result.push(format!("rtt_ok={} rtt_median_ms={:.1}", ok.len(), ok.get(ok.len() / 2).copied().unwrap_or(f64::NAN)));

    // A port nobody listens on.
    let mut dc = -1;
    let rc = unsafe { tailscale_dial(b, c("udp").as_ptr(), c(&format!("{ip}:7001")).as_ptr(), &mut dc) };
    let w = if rc == 0 { write(dc, b"hello") } else { -1 };
    let back = if rc == 0 { reads(dc, Duration::from_secs(2)).len() } else { 0 };
    say!("B dial udp {ip}:7001 (no listener) -> {rc}; write -> {w}; reads in 2 s: {back}");
    result.push(format!("closed_dial={rc}"));

    // The close: B's end, then A's; the patch logs each cleanup.
    let logs = |who: &str| std::fs::read_to_string(format!("{work}/sandhi-exp-udp{who}{pid}.tsnet.log")).unwrap_or_default();
    let closed = |who: &str| logs(who).lines().filter(|l| l.contains("libtailscale.udp: closed")).map(str::to_string).collect::<Vec<_>>();
    let before = (closed("a").len(), closed("b").len());
    // With SANDHI_EXP_EMPTY_CLOSE set, each end first writes an empty datagram, the way
    // sandhi would end a flow on darwin, where the socketpair carries no close.
    let empty = std::env::var_os("SANDHI_EXP_EMPTY_CLOSE").is_some();
    if empty {
        say!("B wrote an empty datagram -> {}", write(bc, &[]));
    }
    unsafe { libc::close(bc) };
    thread::sleep(Duration::from_secs(3));
    let b_after = closed("b");
    say!("B closed its end; B's log has {} new cleanup line(s): {:?}", b_after.len() - before.1, b_after.last());
    if empty {
        say!("A wrote an empty datagram -> {}", write(ac, &[]));
    }
    unsafe { libc::close(ac) };
    thread::sleep(Duration::from_secs(3));
    let a_after = closed("a");
    say!("A closed its end; A's log has {} new cleanup line(s): {:?}", a_after.len() - before.0, a_after.last());
    result.push(format!("b_close_seen={} a_close_seen={}", b_after.len() > before.1, a_after.len() > before.0));

    unsafe { tailscale_close(a); tailscale_close(b) };
    println!("===RESULT=== {}", result.join(" "));
    std::process::exit(0);
}
