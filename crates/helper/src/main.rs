//! sandhi-helper: the darwin root helper of ADR-0008 and ADR-0009. Run by launchd as root.
//!
//! It listens on a unix socket anyone may connect to. A caller that is the configured user
//! (`LOCAL_PEERCRED`) gets a new `utun`, with `198.19.0.1` and the route `198.19.0.0/16`
//! set: one message, the device's name with its descriptor attached (SCM_RIGHTS). Any other
//! caller gets `refused`, a failure `error <why>`. The helper then waits for the caller to
//! hang up, as sandhi does when it stops; the `utun` and its route go with the caller's
//! descriptor ([[EXP-20261128-qg18as]]).
//!
//! The resolver files that send each configured domain to sandhi's DNS on
//! `127.0.0.1:<port>` are written when the helper starts and removed when it is stopped,
//! not with each sandhi: macOS has taken anything from 0.3 s to never to act on a change in
//! `/etc/resolver` ([[EXP-20261207-msw2gc]], [[EXP-20261207-rj0dy0]],
//! [[EXP-20261208-08hnzq]]). After each write and removal the helper sends mDNSResponder a
//! HUP, with which a change was acted on in under 0.25 s on a fresh boot
//! ([[EXP-20261209-psg601]]). While no sandhi is
//! connected the helper holds that port itself and answers every query SERVFAIL, so lookups
//! fail at once instead of stalling 30 s on a port nothing answers ([[EXP-20261128-rn6jge]]);
//! it lets go of the port before it hands sandhi the device, and takes it back when sandhi
//! hangs up.
//!
//! What it may do comes from its own arguments, set by root (neusis), never from the
//! caller: the user, the domains, the port. It writes and removes only files of its own
//! exact form, `nameserver 127.0.0.1` and a `port` line, so a resolver file it did not
//! write (neusis's `ts.net`, the system tailscaled's) is left alone; not a comment, as
//! macOS does not pick up a new file that starts with one. One caller at a time; the next
//! waits until the first hangs up.

use std::fs;
use std::io::{self, Read, Write};
use std::net::UdpSocket;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::Parser;


#[derive(Parser, Debug)]
#[command(about = "sandhi's darwin root helper: a utun and resolver files for one user's sandhi")]
struct Args {
    /// The socket sandhi asks on.
    #[arg(long, default_value = "/var/run/sandhi-helper.sock")]
    socket: PathBuf,
    /// The user whose sandhi is served, by name or uid.
    #[arg(long)]
    user: String,
    /// The port sandhi's DNS answers on, on 127.0.0.1.
    #[arg(long, default_value_t = 53053)]
    dns_port: u16,
    /// A domain to send to sandhi's DNS; repeated for each.
    #[arg(long = "domain")]
    domains: Vec<String>,
    /// Where the resolver files go.
    #[arg(long, default_value = "/etc/resolver")]
    resolver_dir: PathBuf,
}

fn say(what: &str) {
    eprintln!("sandhi-helper: {what}");
}

fn main() {
    if let Err(e) = run(Args::parse()) {
        say(&format!("{e:#}"));
        std::process::exit(1);
    }
}

fn run(args: Args) -> Result<()> {
    os::check_root()?;
    for d in &args.domains {
        check_domain(d)?;
    }
    let resolvers = Arc::new(Resolvers { dir: args.resolver_dir.clone(), domains: args.domains.clone(), port: args.dns_port });
    let uid = os::uid_of(&args.user)?;
    // Signals are taken by one thread, which removes the files and exits.
    os::on_stop({
        let resolvers = resolvers.clone();
        move || {
            resolvers.remove();
            os::reload_resolvers();
            say("stopped; resolver files removed");
        }
    })?;
    let written = resolvers.write().context("writing the resolver files")?;
    os::reload_resolvers();
    let mut stand_in = Some(StandIn::start(args.dns_port));
    if args.socket.exists() {
        fs::remove_file(&args.socket).with_context(|| format!("removing the stale {}", args.socket.display()))?;
    }
    let listener = UnixListener::bind(&args.socket).with_context(|| format!("binding {}", args.socket.display()))?;
    // Anyone may ask; the caller's uid decides the answer.
    os::chmod(&args.socket, 0o666)?;
    say(&format!("serving uid {uid} on {}; resolver files {written:?} to port {}", args.socket.display(), args.dns_port));
    for conn in listener.incoming() {
        let conn = match conn {
            Ok(c) => c,
            Err(e) => {
                say(&format!("accepting: {e}"));
                continue;
            }
        };
        if let Err(e) = session(conn, uid, &mut stand_in) {
            say(&format!("{e:#}"));
        }
        if stand_in.is_none() {
            stand_in = Some(StandIn::start(args.dns_port));
        }
    }
    Ok(())
}

/// One caller, from its question to its hang-up. The stand-in DNS is stopped for a caller
/// that gets a device, and left for the caller of `run` to start again.
fn session(mut conn: UnixStream, uid: u32, stand_in: &mut Option<StandIn>) -> Result<()> {
    let caller = os::peer_uid(&conn).context("the caller's uid")?;
    if caller != uid {
        say(&format!("caller uid {caller}: refused"));
        let _ = conn.write_all(b"refused");
        return Ok(());
    }
    // The port is sandhi's from before it has the device: it binds it right after.
    if let Some(s) = stand_in.take() {
        s.stop();
    }
    let device = match os::make_utun() {
        Ok(d) => d,
        Err(e) => {
            let _ = conn.write_all(format!("error {e:#}").as_bytes());
            return Err(e);
        }
    };
    os::send_fd(&conn, &device.name, &device.fd).context("passing the descriptor")?;
    say(&format!("caller uid {caller}: passed {}", device.name));
    drop(device);
    // Until the caller hangs up; anything it sends is ignored.
    let mut buf = [0u8; 64];
    while matches!(conn.read(&mut buf), Ok(n) if n > 0) {}
    say("the caller hung up");
    Ok(())
}

/// The DNS server while no sandhi is: SERVFAIL to every query on `127.0.0.1:<port>`. Its
/// thread binds the port as soon as it is free (sandhi may still hold it for a moment after
/// it hangs up) and lets go of it when stopped.
struct StandIn {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

impl StandIn {
    fn start(port: u16) -> StandIn {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::spawn(move || {
            let mut waited = false;
            let socket = loop {
                if flag.load(Ordering::SeqCst) {
                    return;
                }
                match UdpSocket::bind(("127.0.0.1", port)) {
                    Ok(s) => break s,
                    Err(e) => {
                        if !waited {
                            say(&format!("port {port} is busy ({e}); waiting for it"));
                            waited = true;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            };
            let _ = socket.set_read_timeout(Some(Duration::from_millis(100)));
            say(&format!("answering SERVFAIL on 127.0.0.1:{port} while no sandhi is connected"));
            let mut buf = [0u8; 1500];
            while !flag.load(Ordering::SeqCst) {
                if let Ok((n, from)) = socket.recv_from(&mut buf)
                    && let Some(reply) = servfail(&buf[..n])
                {
                    let _ = socket.send_to(&reply, from);
                }
            }
        });
        StandIn { stop, thread }
    }

    /// Returns once the port is free.
    fn stop(self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.thread.join();
    }
}

/// SERVFAIL for a DNS query: its id, opcode and RD, and its question; no EDNS. None for
/// what is not a query with one well-formed question.
fn servfail(q: &[u8]) -> Option<Vec<u8>> {
    if q.len() < 12 || q[2] & 0x80 != 0 || u16::from_be_bytes([q[4], q[5]]) != 1 {
        return None;
    }
    let mut i = 12;
    loop {
        let len = *q.get(i)? as usize;
        if len == 0 {
            break;
        }
        if len > 63 {
            return None;
        }
        i += 1 + len;
    }
    let end = i + 1 + 4;
    if end > q.len() {
        return None;
    }
    let mut r = Vec::with_capacity(end);
    r.extend_from_slice(&q[..2]);
    r.push(0x80 | (q[2] & 0x79)); // QR, the opcode and RD; not AA or TC
    r.push(0x02); // SERVFAIL
    r.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0]);
    r.extend_from_slice(&q[12..end]);
    Some(r)
}

/// A domain becomes a file name under the resolver directory: plain DNS labels only.
fn check_domain(d: &str) -> Result<()> {
    let ok = !d.is_empty()
        && d.len() <= 253
        && d.split('.').all(|l| !l.is_empty() && l.len() <= 63 && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
    if !ok {
        bail!("{d:?} is not a domain");
    }
    Ok(())
}

/// The resolver files for the configured domains.
struct Resolvers {
    dir: PathBuf,
    domains: Vec<String>,
    port: u16,
}

impl Resolvers {
    /// Writes each domain's file, unless a file the helper did not write is there; the
    /// domains written.
    fn write(&self) -> io::Result<Vec<String>> {
        fs::create_dir_all(&self.dir)?;
        let mut written = Vec::new();
        for d in &self.domains {
            let path = self.dir.join(d);
            if path.symlink_metadata().is_ok() && !ours(&path) {
                say(&format!("{} is not ours; left alone", path.display()));
                continue;
            }
            fs::write(&path, format!("nameserver 127.0.0.1\nport {}\n", self.port))?;
            written.push(d.clone());
        }
        Ok(written)
    }

    /// Removes each domain's file that the helper wrote.
    fn remove(&self) {
        for d in &self.domains {
            let path = self.dir.join(d);
            if ours(&path)
                && let Err(e) = fs::remove_file(&path)
            {
                say(&format!("removing {}: {e}", path.display()));
            }
        }
    }
}

/// Whether `path` is a regular file of the helper's form: `nameserver 127.0.0.1` and a
/// `port`, nothing else. A port from an earlier configuration counts, so a file left with
/// it is still cleaned up.
fn ours(path: &Path) -> bool {
    let form = |t: &str| {
        let lines: Vec<&str> = t.lines().collect();
        matches!(lines.as_slice(), ["nameserver 127.0.0.1", port]
            if port.strip_prefix("port ").is_some_and(|p| p.parse::<u16>().is_ok()))
    };
    path.symlink_metadata().is_ok_and(|m| m.is_file()) && fs::read_to_string(path).is_ok_and(|t| form(&t))
}

#[cfg(target_os = "macos")]
mod os {
    use std::ffi::CString;
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::net::UnixStream;
    use std::path::Path;
    use std::process::Command;

    use anyhow::{Context, Result, bail};

    pub struct Utun {
        pub fd: OwnedFd,
        pub name: String,
    }

    /// Blocks SIGTERM, SIGINT and SIGHUP in this thread, and so in the threads it starts
    /// after, and takes them on a thread of their own: `then`, and exit.
    pub fn on_stop(then: impl FnOnce() + Send + 'static) -> Result<()> {
        // SAFETY: sigset_t is plain data, filled by sigemptyset/sigaddset before use.
        let set = unsafe {
            let mut set: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            for s in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
                libc::sigaddset(&mut set, s);
            }
            if libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut()) != 0 {
                bail!("blocking the stop signals");
            }
            set
        };
        std::thread::spawn(move || {
            let mut sig = 0;
            // SAFETY: the set is ours; sigwait writes the signal taken into `sig`.
            unsafe { libc::sigwait(&set, &mut sig) };
            then();
            std::process::exit(0);
        });
        Ok(())
    }

    pub fn check_root() -> Result<()> {
        // SAFETY: no arguments, no memory.
        if unsafe { libc::geteuid() } != 0 {
            bail!("must run as root: only root makes a utun and writes /etc/resolver");
        }
        Ok(())
    }

    pub fn uid_of(user: &str) -> Result<u32> {
        if let Ok(uid) = user.parse() {
            return Ok(uid);
        }
        let name = CString::new(user)?;
        // SAFETY: getpwnam returns null or a pointer to static storage, read at once.
        let pw = unsafe { libc::getpwnam(name.as_ptr()) };
        if pw.is_null() {
            bail!("no user {user:?}");
        }
        Ok(unsafe { (*pw).pw_uid })
    }

    pub fn chmod(path: &Path, mode: u32) -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).with_context(|| format!("chmod {}", path.display()))
    }

    pub fn peer_uid(s: &UnixStream) -> io::Result<u32> {
        // SAFETY: xucred is plain data, sized for the getsockopt that fills it.
        unsafe {
            let mut cred: libc::xucred = std::mem::zeroed();
            let mut len = std::mem::size_of::<libc::xucred>() as libc::socklen_t;
            if libc::getsockopt(s.as_raw_fd(), libc::SOL_LOCAL, libc::LOCAL_PEERCRED, (&raw mut cred).cast(), &mut len) < 0 {
                return Err(io::Error::last_os_error());
            }
            if cred.cr_version != libc::XUCRED_VERSION {
                return Err(io::Error::other(format!("xucred version {}", cred.cr_version)));
            }
            Ok(cred.cr_uid)
        }
    }

    /// A new `utun` (the kernel picks the unit) with its address and route.
    pub fn make_utun() -> Result<Utun> {
        // SAFETY: plain libc calls on a descriptor owned as soon as it is open; the structs
        // passed outlive each call.
        let fd = unsafe {
            let fd = libc::socket(libc::PF_SYSTEM, libc::SOCK_DGRAM, libc::SYSPROTO_CONTROL);
            if fd < 0 {
                return Err(io::Error::last_os_error()).context("a system control socket");
            }
            let fd = OwnedFd::from_raw_fd(fd);
            libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC);
            let mut info: libc::ctl_info = std::mem::zeroed();
            for (d, s) in info.ctl_name.iter_mut().zip(b"com.apple.net.utun_control") {
                *d = *s as libc::c_char;
            }
            if libc::ioctl(fd.as_raw_fd(), libc::CTLIOCGINFO, &mut info) < 0 {
                return Err(io::Error::last_os_error()).context("the utun control's id");
            }
            let addr = libc::sockaddr_ctl {
                sc_len: std::mem::size_of::<libc::sockaddr_ctl>() as u8,
                sc_family: libc::AF_SYSTEM as u8,
                ss_sysaddr: libc::AF_SYS_CONTROL as u16,
                sc_id: info.ctl_id,
                sc_unit: 0,
                sc_reserved: [0; 5],
            };
            if libc::connect(fd.as_raw_fd(), (&raw const addr).cast(), std::mem::size_of_val(&addr) as libc::socklen_t) < 0 {
                return Err(io::Error::last_os_error()).context("creating a utun");
            }
            fd
        };
        let mut name = [0u8; 32];
        let mut len = name.len() as libc::socklen_t;
        // SAFETY: the buffer and its length are ours and outlive the call.
        if unsafe { libc::getsockopt(fd.as_raw_fd(), libc::SYSPROTO_CONTROL, libc::UTUN_OPT_IFNAME, name.as_mut_ptr().cast(), &mut len) } < 0 {
            return Err(io::Error::last_os_error()).context("the utun's name");
        }
        let name = String::from_utf8_lossy(&name[..len as usize]).trim_end_matches('\0').to_string();
        run("/sbin/ifconfig", &[&name, "inet", "198.19.0.1", "198.19.0.1", "up"])?;
        run("/sbin/route", &["-n", "add", "-net", "198.19.0.0/16", "-interface", &name])?;
        Ok(Utun { fd, name })
    }

    /// A HUP to mDNSResponder, so macOS acts on a change in `/etc/resolver` now rather than
    /// whenever it next rebuilds its DNS configuration; a failure is only said.
    pub fn reload_resolvers() {
        if let Err(e) = run("/usr/bin/killall", &["-HUP", "mDNSResponder"]) {
            super::say(&format!("{e:#}"));
        }
    }

    fn run(cmd: &str, args: &[&str]) -> Result<()> {
        let out = Command::new(cmd).args(args).output().with_context(|| format!("running {cmd}"))?;
        if !out.status.success() {
            bail!("{cmd} {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim());
        }
        Ok(())
    }

    /// One message, `name`, with `fd` attached.
    pub fn send_fd(conn: &UnixStream, name: &str, fd: &OwnedFd) -> io::Result<()> {
        let mut data = name.as_bytes().to_vec();
        let mut iov = libc::iovec { iov_base: data.as_mut_ptr().cast(), iov_len: data.len() };
        let mut control = [0u64; 8];
        // SAFETY: msghdr and its control buffer are ours and outlive the sendmsg call.
        unsafe {
            let mut msg: libc::msghdr = std::mem::zeroed();
            msg.msg_iov = &mut iov;
            msg.msg_iovlen = 1;
            msg.msg_control = control.as_mut_ptr().cast();
            msg.msg_controllen = libc::CMSG_SPACE(4) as _;
            let c = libc::CMSG_FIRSTHDR(&msg);
            (*c).cmsg_level = libc::SOL_SOCKET;
            (*c).cmsg_type = libc::SCM_RIGHTS;
            (*c).cmsg_len = libc::CMSG_LEN(4) as _;
            std::ptr::write_unaligned(libc::CMSG_DATA(c) as *mut libc::c_int, fd.as_raw_fd());
            if libc::sendmsg(conn.as_raw_fd(), &msg, 0) < 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }
}

/// The helper is darwin's; elsewhere it builds, for the workspace, and refuses to run.
#[cfg(not(target_os = "macos"))]
mod os {
    use std::io;
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::path::Path;

    use anyhow::{Result, bail};

    pub struct Utun {
        pub fd: OwnedFd,
        pub name: String,
    }

    pub fn on_stop(_: impl FnOnce() + Send + 'static) -> Result<()> {
        bail!("sandhi-helper is for darwin")
    }
    pub fn check_root() -> Result<()> {
        bail!("sandhi-helper is for darwin; on Linux nixosModules.sandhi makes the TUN")
    }
    pub fn uid_of(_: &str) -> Result<u32> {
        bail!("sandhi-helper is for darwin")
    }
    pub fn chmod(_: &Path, _: u32) -> Result<()> {
        bail!("sandhi-helper is for darwin")
    }
    pub fn peer_uid(_: &UnixStream) -> io::Result<u32> {
        Err(io::Error::other("sandhi-helper is for darwin"))
    }
    pub fn make_utun() -> Result<Utun> {
        bail!("sandhi-helper is for darwin")
    }
    pub fn reload_resolvers() {}
    pub fn send_fd(_: &UnixStream, _: &str, _: &OwnedFd) -> io::Result<()> {
        Err(io::Error::other("sandhi-helper is for darwin"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolvers(dir: &tempfile::TempDir) -> Resolvers {
        Resolvers { dir: dir.path().join("resolver"), domains: vec!["tail1234.ts.net".into(), "tail9999.ts.net".into()], port: 53053 }
    }

    #[test]
    fn files_are_written_for_each_domain_and_removed_after() {
        let d = tempfile::tempdir().unwrap();
        let r = resolvers(&d);
        assert_eq!(r.write().unwrap(), ["tail1234.ts.net", "tail9999.ts.net"]);
        let text = fs::read_to_string(r.dir.join("tail1234.ts.net")).unwrap();
        assert_eq!(text, "nameserver 127.0.0.1\nport 53053\n");
        r.remove();
        assert!(!r.dir.join("tail1234.ts.net").exists() && !r.dir.join("tail9999.ts.net").exists());
    }

    #[test]
    fn a_file_not_ours_is_left_alone() {
        let d = tempfile::tempdir().unwrap();
        let r = resolvers(&d);
        fs::create_dir_all(&r.dir).unwrap();
        fs::write(r.dir.join("tail9999.ts.net"), "nameserver 100.100.100.100\n").unwrap();
        fs::write(r.dir.join("other.ts.net"), "nameserver 127.0.0.1\nport 53\nsearch_order 1\n").unwrap();
        std::os::unix::fs::symlink("/etc/static/resolver/ts.net", r.dir.join("tail1234.ts.net")).unwrap();
        assert!(r.write().unwrap().is_empty());
        r.remove();
        assert_eq!(fs::read_to_string(r.dir.join("tail9999.ts.net")).unwrap(), "nameserver 100.100.100.100\n");
        assert!(r.dir.join("tail1234.ts.net").symlink_metadata().is_ok());
        assert!(!ours(&r.dir.join("other.ts.net")));
    }

    #[test]
    fn a_file_left_with_another_port_is_still_ours() {
        let d = tempfile::tempdir().unwrap();
        let r = resolvers(&d);
        fs::create_dir_all(&r.dir).unwrap();
        fs::write(r.dir.join("tail1234.ts.net"), "nameserver 127.0.0.1\nport 53153\n").unwrap();
        r.remove();
        assert!(!r.dir.join("tail1234.ts.net").exists());
    }

    /// A query for `ghost001.tail1234.ts.net` A, id 0x4242, RD, with an EDNS OPT record.
    fn query() -> Vec<u8> {
        let mut q = vec![0x42, 0x42, 0x01, 0x20, 0, 1, 0, 0, 0, 0, 0, 1];
        for l in ["ghost001", "tail1234", "ts", "net"] {
            q.push(l.len() as u8);
            q.extend_from_slice(l.as_bytes());
        }
        q.extend_from_slice(&[0, 0, 1, 0, 1]);
        q.extend_from_slice(&[0, 0, 41, 4, 208, 0, 0, 0, 0, 0, 0]);
        q
    }

    #[test]
    fn a_query_gets_servfail_with_its_id_and_question() {
        let q = query();
        let r = servfail(&q).unwrap();
        assert_eq!(&r[..2], &[0x42, 0x42]);
        assert_eq!(r[2], 0x81, "QR and RD");
        assert_eq!(r[3] & 0x0f, 2, "SERVFAIL");
        assert_eq!(&r[4..12], &[0, 1, 0, 0, 0, 0, 0, 0]);
        assert_eq!(&r[12..], &q[12..q.len() - 11], "the question, no OPT");
    }

    #[test]
    fn what_is_not_a_plain_query_gets_nothing() {
        let mut reply = query();
        reply[2] |= 0x80;
        let mut two = query();
        two[5] = 2;
        for bad in [vec![0u8; 5], reply, two, query()[..20].to_vec()] {
            assert_eq!(servfail(&bad), None);
        }
    }

    #[test]
    fn the_stand_in_answers_and_lets_go_of_the_port() {
        let port = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let s = StandIn::start(port);
        let client = UdpSocket::bind("127.0.0.1:0").unwrap();
        client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut buf = [0u8; 512];
        let mut got = None;
        for _ in 0..20 {
            client.send_to(&query(), ("127.0.0.1", port)).unwrap();
            if client.recv(&mut buf).is_ok() {
                got = Some(buf[3] & 0x0f);
                break;
            }
        }
        assert_eq!(got, Some(2));
        s.stop();
        let taken = UdpSocket::bind(("127.0.0.1", port)).expect("the port is free after stop");
        // and a stand-in started while the port is taken waits for it
        let s = StandIn::start(port);
        std::thread::sleep(Duration::from_millis(300));
        drop(taken);
        let mut got = None;
        for _ in 0..30 {
            client.send_to(&query(), ("127.0.0.1", port)).unwrap();
            client.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
            if client.recv(&mut buf).is_ok() {
                got = Some(buf[3] & 0x0f);
                break;
            }
        }
        assert_eq!(got, Some(2));
        s.stop();
    }

    #[test]
    fn only_plain_domains_become_file_names() {
        for ok in ["tail1234.ts.net", "a", "x-1.example"] {
            check_domain(ok).unwrap();
        }
        for bad in ["", "../etc/hosts", "a/b", ".ts.net", "ts.net.", "a..b", "spa ce"] {
            assert!(check_domain(bad).is_err(), "{bad:?}");
        }
    }
}
