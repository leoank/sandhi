//! The TUN front end (ADR-0008): every TCP flow to `198.19.0.0/16` is terminated by a
//! userspace stack, netstack-smoltcp through tun-rs ([[EXP-20261128-r57nww]],
//! [[EXP-20261207-kcqt92]]), and dialled through the backend of the peer DNS gave its
//! destination address to. UDP the same way, a flow per (source, destination), each a UDP
//! connection through the backend, ended after [`UDP_IDLE`] without a datagram either way
//! (phase 3, [[EXP-20261211-bk7d7h]]). An ICMP echo request to a peer's address is answered
//! here, with an echo reply sent when the peer answers a ping through its backend, so `ping`
//! shows the real round trip; nothing is sent when it does not (ADR-0011).
//!
//! The device is not sandhi's to make: on Linux neusis makes `sandhi0` owned by this user
//! and sandhi opens it by name; on darwin a root helper makes a `utun` with its address and
//! route and passes the descriptor over a unix socket, and the `utun` and its route go when
//! sandhi lets go of it ([[EXP-20261128-qg18as]]).

use std::collections::HashMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::os::fd::{FromRawFd, IntoRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};
use futures::{SinkExt, StreamExt};
use netstack_smoltcp::StackBuilder;
use netstack_smoltcp::udp::UdpMsg;

use crate::backend::BoxIo;
use crate::config::TunConfig;
use crate::daemon::{Daemon, UDP_IDLE};

/// The devices' MTU as made: tuntap's and `utun`'s default.
const MTU: usize = 1500;

/// A TUN, and on darwin the helper's socket, held open for as long as the device is used.
pub struct Device {
    fd: OwnedFd,
    _helper: Option<UnixStream>,
    /// The device's name, as it was opened or as the helper said.
    pub name: String,
}

impl Device {
    pub fn open(config: &TunConfig) -> Result<Device> {
        match (&config.device, &config.helper) {
            (Some(name), _) => {
                let fd = attach(name).with_context(|| format!("opening the TUN {name}"))?;
                Ok(Device { fd, _helper: None, name: name.clone() })
            }
            (None, Some(path)) => {
                let (fd, what, helper) = receive(path).with_context(|| format!("the TUN from the helper at {}", path.display()))?;
                tracing::info!(device = %what, "received the TUN from the helper");
                Ok(Device { fd, _helper: Some(helper), name: what })
            }
            (None, None) => bail!("[tun] names no device"),
        }
    }
}

/// Connections dialled for a held SYN, by (caller, destination); None while dialling.
type Dialled = Arc<Mutex<HashMap<(SocketAddr, SocketAddr), Option<BoxIo>>>>;

/// Runs the stack on `device` until reading it fails.
pub async fn serve(daemon: Arc<Daemon>, device: Device) -> Result<()> {
    let Device { fd, _helper: helper, name } = device;
    let report = daemon.frontends.get("tun");
    // SAFETY: `fd` is a TUN descriptor (Linux: IFF_TUN | IFF_NO_PI), owned from here on.
    let dev = Arc::new(unsafe { tun_rs::AsyncDevice::from_fd(fd.into_raw_fd()) }.context("the TUN")?);
    let (stack, runner, udp, tcp) = StackBuilder::default()
        .enable_tcp(true)
        .enable_udp(true)
        .enable_icmp(false)
        .mtu(MTU)
        .build()
        .context("the userspace stack")?;
    if let Some(runner) = runner {
        tokio::spawn(runner);
    }
    if let Some(udp) = udp {
        tokio::spawn(udp_flows(daemon.clone(), udp));
    }
    let (mut to_stack, mut from_stack) = stack.split();
    // Every packet reaches the stack through one task, so a held SYN can be let in later.
    let (inject, mut injected) = tokio::sync::mpsc::channel::<Vec<u8>>(256);
    tokio::spawn(async move {
        while let Some(p) = injected.recv().await {
            // a packet the stack refuses is dropped, not taken for the stack's end
            if let Err(e) = to_stack.send(p).await {
                tracing::debug!(error = %e, "the stack refused a packet");
            }
        }
    });
    // A new connection's SYN is held while its peer is dialled: the stack then gets the SYN
    // and the flow it accepts the dialled connection, or the caller gets a RST, as from a
    // closed port, and not a handshake followed by a close.
    let dialled: Dialled = Arc::default();
    let reader = dev.clone();
    let (held, d, writer) = (dialled.clone(), daemon.clone(), dev.clone());
    let reading = tokio::spawn(async move {
        let mut buf = vec![0u8; 65536];
        loop {
            let n = reader.recv(&mut buf).await?;
            let packet = buf[..n].to_vec();
            // The stack does not reassemble fragments, and a UDP datagram's first fragment
            // ends its UDP stream for good (netstack-smoltcp 0.2.5 reads it as a truncated
            // datagram), so fragments go no further: datagrams over the MTU are lost.
            if fragment(&packet) {
                tracing::debug!(bytes = n, "dropped an IP fragment");
                d.frontends.get("tun").count("fragments_dropped");
                continue;
            }
            if let Some(to) = echo_request(&packet) {
                let (d, writer) = (d.clone(), writer.clone());
                tokio::spawn(async move {
                    let report = d.frontends.get("tun");
                    let pinged = d.ping_addr(to).await;
                    report.count(if matches!(pinged, Ok(Some(_))) { "pings_answered" } else { "pings_unanswered" });
                    match pinged {
                        Ok(Some(_)) => {
                            if let Some(reply) = echo_reply(&packet)
                                && let Err(e) = writer.send(&reply).await
                            {
                                tracing::debug!(error = %e, "writing an echo reply to the TUN");
                            }
                        }
                        Ok(None) => tracing::debug!(%to, "no answer to a ping"),
                        Err(e) => tracing::debug!(%to, error = %format!("{e:#}"), "ping refused"),
                    }
                });
                continue;
            }
            if let Some((from, to)) = syn(&packet) {
                let mut map = held.lock().unwrap();
                match map.get(&(from, to)) {
                    Some(None) => continue, // a retransmission while the peer is dialled
                    Some(Some(_)) => {}      // dialled; the stack has it or will
                    None => {
                        map.insert((from, to), None);
                        let (held, d, writer, inject) = (held.clone(), d.clone(), writer.clone(), inject.clone());
                        tokio::spawn(async move {
                            match d.open_addr(to).await {
                                Ok(peer) => {
                                    held.lock().unwrap().insert((from, to), Some(peer));
                                    let _ = inject.send(packet).await;
                                }
                                Err(e) => {
                                    held.lock().unwrap().remove(&(from, to));
                                    d.frontends.get("tun").count("tcp_refused");
                                    tracing::info!(%from, %to, error = %format!("{e:#}"), "flow refused");
                                    if let Some(rst) = reset(&packet)
                                        && let Err(e) = writer.send(&rst).await
                                    {
                                        tracing::debug!(error = %e, "writing a RST to the TUN");
                                    }
                                }
                            }
                        });
                        continue;
                    }
                }
            }
            if inject.send(packet).await.is_err() {
                return Ok::<_, io::Error>(());
            }
        }
    });
    tokio::spawn(async move {
        while let Some(Ok(packet)) = from_stack.next().await {
            if let Err(e) = dev.send(&packet).await {
                tracing::debug!(error = %e, "writing to the TUN");
            }
        }
    });
    let mut flows = tcp.context("the stack's TCP")?;
    tracing::info!("the TUN front end is up");
    report.set(crate::frontend::State::Running, format!("{name}, 198.19.0.0/16"));
    let accepting = async {
        while let Some((flow, _, _)) = flows.next().await {
            let daemon = daemon.clone();
            let ready = dialled.lock().unwrap().remove(&(*flow.local_addr(), *flow.remote_addr())).flatten();
            tokio::spawn(async move {
                let (from, to) = (*flow.local_addr(), *flow.remote_addr());
                let peer = match ready {
                    Some(peer) => Ok(peer),
                    None => daemon.open_addr(to).await,
                };
                let report = daemon.frontends.get("tun");
                match peer {
                    Ok(mut peer) => {
                        tracing::info!(%from, %to, "flow");
                        report.count("tcp_flows");
                        report.count("tcp_open");
                        let mut flow = flow;
                        if let Ok((out, back)) = tokio::io::copy_bidirectional(&mut flow, &mut peer).await {
                            report.add("bytes_out", out);
                            report.add("bytes_in", back);
                        }
                        report.drop_one("tcp_open");
                    }
                    Err(e) => {
                        report.count("tcp_refused");
                        tracing::info!(%from, %to, error = %format!("{e:#}"), "flow refused")
                    }
                }
            });
        }
    };
    tokio::select! {
        r = reading => r?.context("reading the TUN")?,
        _ = accepting => bail!("the stack stopped accepting"),
    }
    drop(helper);
    bail!("the stack stopped taking packets")
}

type FlowKey = (SocketAddr, SocketAddr);

/// The stack's UDP: each datagram goes to its (source, destination) flow, a new flow dialled
/// through the destination's backend; replies go back into the stack from the destination.
async fn udp_flows(daemon: Arc<Daemon>, socket: netstack_smoltcp::UdpSocket) {
    let (mut from_stack, mut to_stack) = socket.split();
    let (back, mut backs) = tokio::sync::mpsc::channel::<UdpMsg>(256);
    tokio::spawn(async move {
        while let Some(m) = backs.recv().await {
            if to_stack.send(m).await.is_err() {
                return;
            }
        }
    });
    // A flow that ends says so with its key and number, so a newer flow on the same key
    // is not taken for it.
    let (ended, mut ends) = tokio::sync::mpsc::unbounded_channel::<(FlowKey, u64)>();
    let mut flows: HashMap<FlowKey, (u64, tokio::sync::mpsc::Sender<Vec<u8>>)> = HashMap::new();
    let mut next = 0u64;
    loop {
        tokio::select! {
            m = from_stack.next() => {
                let Some((data, from, to)) = m else {
                    tracing::error!("the stack's UDP stopped; no more UDP through the TUN");
                    return;
                };
                let key = (from, to);
                if let Some((_, tx)) = flows.get(&key) {
                    match tx.try_send(data) {
                        Ok(()) => continue,
                        // a flow still dialling or behind drops what it cannot hold, as UDP may
                        Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => continue,
                        Err(tokio::sync::mpsc::error::TrySendError::Closed(d)) => {
                            flows.remove(&key);
                            start_flow(&daemon, &mut flows, &mut next, key, d, &back, &ended);
                        }
                    }
                } else {
                    start_flow(&daemon, &mut flows, &mut next, key, data, &back, &ended);
                }
            }
            Some((key, n)) = ends.recv() => {
                if flows.get(&key).is_some_and(|(m, _)| *m == n) {
                    flows.remove(&key);
                }
            }
        }
    }
}

fn start_flow(
    daemon: &Arc<Daemon>,
    flows: &mut HashMap<FlowKey, (u64, tokio::sync::mpsc::Sender<Vec<u8>>)>,
    next: &mut u64,
    key: FlowKey,
    first: Vec<u8>,
    back: &tokio::sync::mpsc::Sender<UdpMsg>,
    ended: &tokio::sync::mpsc::UnboundedSender<(FlowKey, u64)>,
) {
    let (tx, rx) = tokio::sync::mpsc::channel(64);
    let _ = tx.try_send(first);
    *next += 1;
    flows.insert(key, (*next, tx));
    let (daemon, back, ended, n) = (daemon.clone(), back.clone(), ended.clone(), *next);
    tokio::spawn(async move {
        udp_flow(daemon, key, rx, back).await;
        let _ = ended.send((key, n));
    });
}

/// One UDP flow from the TUN: the destination's backend dialled, datagrams both ways until
/// [`UDP_IDLE`] passes without one or the peer's side ends.
async fn udp_flow(daemon: Arc<Daemon>, (from, to): FlowKey, mut rx: tokio::sync::mpsc::Receiver<Vec<u8>>, back: tokio::sync::mpsc::Sender<UdpMsg>) {
    let report = daemon.frontends.get("tun");
    let peer = match daemon.open_addr_udp(to).await {
        Ok(p) => p,
        Err(e) => {
            report.count("udp_refused");
            tracing::info!(%from, %to, error = %format!("{e:#}"), "udp flow refused");
            return;
        }
    };
    tracing::info!(%from, %to, "udp flow");
    report.count("udp_flows");
    report.count("udp_open");
    let mut buf = vec![0u8; 65536];
    let (mut out, mut back_bytes) = (0u64, 0u64);
    loop {
        tokio::select! {
            d = rx.recv() => match d {
                Some(d) => {
                    out += d.len() as u64;
                    let _ = peer.send(&d).await;
                }
                None => break,
            },
            r = peer.recv(&mut buf) => match r {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    back_bytes += n as u64;
                    if back.send((buf[..n].to_vec(), to, from)).await.is_err() {
                        break;
                    }
                }
            },
            _ = tokio::time::sleep(UDP_IDLE) => break,
        }
    }
    report.add("bytes_out", out);
    report.add("bytes_in", back_bytes);
    report.drop_one("udp_open");
    tracing::debug!(%from, %to, "udp flow ended");
}

/// Whether `p` is a fragment of an IPv4 packet: more fragments follow, or it is not the first.
fn fragment(p: &[u8]) -> bool {
    p.len() >= 20 && p[0] >> 4 == 4 && u16::from_be_bytes([p[6], p[7]]) & 0x3fff != 0
}

/// The destination of an IPv4 ICMP echo request.
fn echo_request(p: &[u8]) -> Option<Ipv4Addr> {
    let ihl = usize::from(*p.first()? & 0x0f) * 4;
    if p[0] >> 4 != 4 || p.get(9) != Some(&1) || ihl < 20 || p.len() < ihl + 8 || p[ihl] != 8 || p[ihl + 1] != 0 {
        return None;
    }
    Some(Ipv4Addr::new(p[16], p[17], p[18], p[19]))
}

/// The echo reply to an IPv4 echo request (RFC 792): from the address it was sent to, its
/// identifier, sequence number and data kept, the checksums made anew.
fn echo_reply(p: &[u8]) -> Option<Vec<u8>> {
    echo_request(p)?;
    let ihl = usize::from(p[0] & 0x0f) * 4;
    let len = usize::from(u16::from_be_bytes([p[2], p[3]]));
    let mut r = p.get(..len)?.to_vec();
    if len < ihl + 8 {
        return None;
    }
    r[12..16].copy_from_slice(&p[16..20]);
    r[16..20].copy_from_slice(&p[12..16]);
    r[8] = 64; // TTL
    r[10..12].fill(0);
    let c = checksum(&r[..ihl], 0);
    r[10..12].copy_from_slice(&c.to_be_bytes());
    r[ihl] = 0; // echo reply
    r[ihl + 2..ihl + 4].fill(0);
    let c = checksum(&r[ihl..], 0);
    r[ihl + 2..ihl + 4].copy_from_slice(&c.to_be_bytes());
    Some(r)
}

/// The addresses of an IPv4 TCP SYN (not a SYN-ACK), from and to.
fn syn(p: &[u8]) -> Option<(SocketAddr, SocketAddr)> {
    let ihl = usize::from(*p.first()? & 0x0f) * 4;
    if p[0] >> 4 != 4 || p.get(9) != Some(&6) || ihl < 20 || p.len() < ihl + 20 {
        return None;
    }
    let tcp = &p[ihl..];
    if tcp[13] & 0x12 != 0x02 {
        return None;
    }
    let addr = |ip: &[u8], port: &[u8]| {
        SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(ip[0], ip[1], ip[2], ip[3]), u16::from_be_bytes([port[0], port[1]])))
    };
    Some((addr(&p[12..16], &tcp[0..2]), addr(&p[16..20], &tcp[2..4])))
}

/// The RST|ACK a closed port sends back for an IPv4 SYN (RFC 9293 3.10.7.1): sequence 0,
/// acknowledging the SYN.
fn reset(p: &[u8]) -> Option<Vec<u8>> {
    syn(p)?;
    let ihl = usize::from(p[0] & 0x0f) * 4;
    let tcp = &p[ihl..];
    let seq = u32::from_be_bytes([tcp[4], tcp[5], tcp[6], tcp[7]]);
    let mut r = vec![0u8; 40];
    r[0] = 0x45;
    r[2..4].copy_from_slice(&40u16.to_be_bytes());
    r[8] = 64; // TTL
    r[9] = 6; // TCP
    r[12..16].copy_from_slice(&p[16..20]); // from the address it was sent to
    r[16..20].copy_from_slice(&p[12..16]);
    let c = checksum(&r[..20], 0);
    r[10..12].copy_from_slice(&c.to_be_bytes());
    r[20..22].copy_from_slice(&tcp[2..4]); // ports swapped
    r[22..24].copy_from_slice(&tcp[0..2]);
    r[28..32].copy_from_slice(&seq.wrapping_add(1).to_be_bytes());
    r[32] = 5 << 4; // data offset: 20 bytes
    r[33] = 0x14; // RST | ACK
    // the pseudo-header: addresses, protocol, TCP length
    let pseudo = [&r[12..20], &[0, 6], &20u16.to_be_bytes()[..]].concat();
    let c = checksum(&r[20..], sum(&pseudo));
    r[36..38].copy_from_slice(&c.to_be_bytes());
    Some(r)
}

fn sum(b: &[u8]) -> u32 {
    b.chunks(2).map(|c| u32::from(u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)]))).sum()
}

/// The Internet checksum of `b`, starting from `start`.
fn checksum(b: &[u8], start: u32) -> u16 {
    let mut s = start + sum(b);
    while s > 0xffff {
        s = (s & 0xffff) + (s >> 16);
    }
    !(s as u16)
}

/// Opens an existing Linux TUN by name, as its owner.
#[cfg(target_os = "linux")]
fn attach(name: &str) -> io::Result<OwnedFd> {
    const TUNSETIFF: libc::c_ulong = 0x4004_54ca;
    if name.len() >= libc::IFNAMSIZ {
        return Err(io::Error::other(format!("{name:?} is too long for an interface name")));
    }
    // SAFETY: plain libc calls; the descriptor is owned as soon as it is open, and the
    // ifreq buffer outlives the ioctl.
    unsafe {
        let fd = libc::open(c"/dev/net/tun".as_ptr(), libc::O_RDWR | libc::O_CLOEXEC);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let fd = OwnedFd::from_raw_fd(fd);
        let mut ifreq = [0u8; 40];
        ifreq[..name.len()].copy_from_slice(name.as_bytes());
        ifreq[16..18].copy_from_slice(&((libc::IFF_TUN | libc::IFF_NO_PI) as i16).to_ne_bytes());
        if libc::ioctl(std::os::fd::AsRawFd::as_raw_fd(&fd), TUNSETIFF, ifreq.as_mut_ptr()) < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(fd)
    }
}

#[cfg(not(target_os = "linux"))]
fn attach(_: &str) -> io::Result<OwnedFd> {
    Err(io::Error::other("a TUN is opened by name on Linux only; on darwin give [tun] helper"))
}

/// The helper's one message: `refused`, or the device's name with its descriptor. The
/// socket is returned to be kept: the helper cleans up when it closes.
fn receive(path: &std::path::Path) -> io::Result<(OwnedFd, String, UnixStream)> {
    use std::os::fd::AsRawFd;
    let s = UnixStream::connect(path)?;
    let mut data = [0u8; 64];
    let mut control = [0u64; 8];
    let mut iov = libc::iovec { iov_base: data.as_mut_ptr().cast(), iov_len: data.len() };
    // SAFETY: msghdr is plain data; every pointer in it outlives the recvmsg call, and a
    // descriptor in the control message is ours once received.
    let (n, fd) = unsafe {
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = control.as_mut_ptr().cast();
        msg.msg_controllen = std::mem::size_of_val(&control) as _;
        let n = libc::recvmsg(s.as_raw_fd(), &mut msg, 0);
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        let c = libc::CMSG_FIRSTHDR(&msg);
        let fd = (!c.is_null() && (*c).cmsg_level == libc::SOL_SOCKET && (*c).cmsg_type == libc::SCM_RIGHTS)
            .then(|| OwnedFd::from_raw_fd(std::ptr::read_unaligned(libc::CMSG_DATA(c) as *const RawFd)));
        (n as usize, fd)
    };
    let what = String::from_utf8_lossy(&data[..n]).into_owned();
    let fd = fd.ok_or_else(|| io::Error::other(format!("the helper said {what:?} and passed no descriptor")))?;
    Ok((fd, what, s))
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::os::unix::net::UnixListener;

    use super::*;

    /// A stand-in helper: passes one end of a socket pair, or refuses.
    fn helper(dir: &tempfile::TempDir, refuse: bool) -> std::path::PathBuf {
        let path = dir.path().join("helper.sock");
        let listener = UnixListener::bind(&path).unwrap();
        std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            if refuse {
                conn.write_all(b"refused").unwrap();
                return;
            }
            let (ours, _theirs) = UnixStream::pair().unwrap();
            let fd = std::os::fd::AsRawFd::as_raw_fd(&ours);
            let mut data = *b"utun9";
            let mut iov = libc::iovec { iov_base: data.as_mut_ptr().cast(), iov_len: data.len() };
            let mut control = [0u64; 8];
            // SAFETY: as in `receive`, for sending.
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
                std::ptr::write_unaligned(libc::CMSG_DATA(c) as *mut RawFd, fd);
                assert!(libc::sendmsg(std::os::fd::AsRawFd::as_raw_fd(&conn), &msg, 0) > 0);
            }
            // the helper waits for the caller to hang up
            let _ = std::io::Read::read(&mut conn, &mut [0u8; 1]);
        });
        path
    }

    #[test]
    fn the_helper_hands_over_a_descriptor() {
        let dir = tempfile::tempdir().unwrap();
        let (fd, what, _keep) = receive(&helper(&dir, false)).unwrap();
        assert_eq!(what, "utun9");
        assert!(std::os::fd::AsRawFd::as_raw_fd(&fd) >= 0);
    }

    #[test]
    fn a_refusal_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let e = receive(&helper(&dir, true)).err().unwrap();
        assert!(e.to_string().contains("said \"refused\""), "{e}");
    }

    /// A SYN from 198.19.0.1:50000 to 198.19.0.7:443, sequence 1000, with a TCP option.
    fn a_syn() -> Vec<u8> {
        let mut p = vec![0x45, 0, 0, 44, 0, 0, 0x40, 0, 64, 6, 0, 0, 198, 19, 0, 1, 198, 19, 0, 7];
        let c = checksum(&p, 0);
        p[10..12].copy_from_slice(&c.to_be_bytes());
        p.extend_from_slice(&50000u16.to_be_bytes());
        p.extend_from_slice(&443u16.to_be_bytes());
        p.extend_from_slice(&1000u32.to_be_bytes());
        p.extend_from_slice(&[0, 0, 0, 0, 0x60, 0x02, 0xff, 0xff, 0, 0, 0, 0, 2, 4, 5, 0xb4]);
        p
    }

    #[test]
    fn a_syn_is_known_by_its_flags_and_addresses() {
        let p = a_syn();
        assert_eq!(syn(&p), Some(("198.19.0.1:50000".parse().unwrap(), "198.19.0.7:443".parse().unwrap())));
        let mut ack = p.clone();
        ack[33] = 0x12; // SYN-ACK
        assert_eq!(syn(&ack), None);
        ack[33] = 0x10; // ACK
        assert_eq!(syn(&ack), None);
        assert_eq!(syn(&p[..30]), None);
        assert_eq!(syn(&[0x60; 60]), None); // IPv6
    }

    #[test]
    fn fragments_are_known_by_their_flag_or_offset() {
        let mut p = a_syn();
        assert!(!fragment(&p));
        p[6] = 0x40; // don't fragment: a whole packet
        assert!(!fragment(&p));
        p[6] = 0x20; // more fragments
        assert!(fragment(&p));
        p[6..8].copy_from_slice(&185u16.to_be_bytes()); // a later one, offset 185 * 8
        assert!(fragment(&p));
        assert!(!fragment(&[0x60; 40])); // IPv6
    }

    #[test]
    fn a_refused_syn_gets_a_reset_that_checks_out() {
        let r = reset(&a_syn()).unwrap();
        assert_eq!(r.len(), 40);
        assert_eq!(checksum(&r[..20], 0), 0, "IP header checksum");
        let pseudo = [&r[12..20], &[0, 6], &20u16.to_be_bytes()[..]].concat();
        assert_eq!(checksum(&r[20..], sum(&pseudo)), 0, "TCP checksum");
        assert_eq!(&r[12..16], &[198, 19, 0, 7]);
        assert_eq!(&r[16..20], &[198, 19, 0, 1]);
        assert_eq!(u16::from_be_bytes([r[20], r[21]]), 443);
        assert_eq!(u16::from_be_bytes([r[22], r[23]]), 50000);
        assert_eq!(u32::from_be_bytes([r[24], r[25], r[26], r[27]]), 0);
        assert_eq!(u32::from_be_bytes([r[28], r[29], r[30], r[31]]), 1001);
        assert_eq!(r[33], 0x14);
    }

    /// An echo request from 198.19.0.1 to 198.19.0.7, identifier 0x1234, sequence 7, an
    /// odd-length payload, and two bytes past its IP length (padding some links add).
    fn an_echo_request() -> Vec<u8> {
        let mut p = vec![0x45, 0, 0, 33, 0, 0, 0, 0, 64, 1, 0, 0, 198, 19, 0, 1, 198, 19, 0, 7];
        let c = checksum(&p, 0);
        p[10..12].copy_from_slice(&c.to_be_bytes());
        let mut icmp = vec![8, 0, 0, 0, 0x12, 0x34, 0, 7, b'a', b'b', b'c', b'd', b'e'];
        let c = checksum(&icmp, 0);
        icmp[2..4].copy_from_slice(&c.to_be_bytes());
        p.extend_from_slice(&icmp);
        p.extend_from_slice(&[0, 0]);
        p
    }

    #[test]
    fn an_echo_request_is_known_by_its_type_and_destination() {
        let p = an_echo_request();
        assert_eq!(echo_request(&p), Some(Ipv4Addr::new(198, 19, 0, 7)));
        let mut reply = p.clone();
        reply[20] = 0; // an echo reply
        assert_eq!(echo_request(&reply), None);
        assert_eq!(echo_request(&a_syn()), None);
        assert_eq!(echo_request(&p[..25]), None);
        assert_eq!(echo_request(&[0x60; 60]), None); // IPv6
    }

    #[test]
    fn an_echo_request_gets_a_reply_that_checks_out() {
        let r = echo_reply(&an_echo_request()).unwrap();
        assert_eq!(r.len(), 33, "cut to the IP length");
        assert_eq!(checksum(&r[..20], 0), 0, "IP header checksum");
        assert_eq!(checksum(&r[20..], 0), 0, "ICMP checksum");
        assert_eq!(&r[12..16], &[198, 19, 0, 7]);
        assert_eq!(&r[16..20], &[198, 19, 0, 1]);
        assert_eq!(r[9], 1);
        assert_eq!(r[20], 0, "echo reply");
        assert_eq!(&r[24..], &[0x12, 0x34, 0, 7, b'a', b'b', b'c', b'd', b'e']);
        assert_eq!(echo_reply(&a_syn()), None);
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn a_device_by_name_is_linux_only() {
        let e = Device::open(&TunConfig { device: Some("sandhi0".into()), helper: None }).err().unwrap();
        assert!(format!("{e:#}").contains("Linux only"), "{e:#}");
    }
}
