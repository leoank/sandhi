//! The TUN front end (ADR-0008): every TCP flow to `198.19.0.0/16` is terminated by a
//! userspace stack, netstack-smoltcp through tun-rs ([[EXP-20261128-r57nww]],
//! [[EXP-20261207-kcqt92]]), and dialled through the backend of the peer DNS gave its
//! destination address to. UDP follows in phase 3; until then the stack takes none.
//!
//! The device is not sandhi's to make: on Linux neusis makes `sandhi0` owned by this user
//! and sandhi opens it by name; on darwin a root helper makes a `utun` with its address and
//! route and passes the descriptor over a unix socket, and the `utun` and its route go when
//! sandhi lets go of it ([[EXP-20261128-qg18as]]).

use std::io;
use std::os::fd::{FromRawFd, IntoRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use futures::{SinkExt, StreamExt};
use netstack_smoltcp::StackBuilder;

use crate::config::TunConfig;
use crate::daemon::Daemon;

/// The devices' MTU as made: tuntap's and `utun`'s default.
const MTU: usize = 1500;

/// A TUN, and on darwin the helper's socket, held open for as long as the device is used.
pub struct Device {
    fd: OwnedFd,
    _helper: Option<UnixStream>,
}

impl Device {
    pub fn open(config: &TunConfig) -> Result<Device> {
        match (&config.device, &config.helper) {
            (Some(name), _) => {
                let fd = attach(name).with_context(|| format!("opening the TUN {name}"))?;
                Ok(Device { fd, _helper: None })
            }
            (None, Some(path)) => {
                let (fd, what, helper) = receive(path).with_context(|| format!("the TUN from the helper at {}", path.display()))?;
                tracing::info!(device = %what, "received the TUN from the helper");
                Ok(Device { fd, _helper: Some(helper) })
            }
            (None, None) => bail!("[tun] names no device"),
        }
    }
}

/// Runs the stack on `device` until reading it fails.
pub async fn serve(daemon: Arc<Daemon>, device: Device) -> Result<()> {
    let Device { fd, _helper: helper } = device;
    // SAFETY: `fd` is a TUN descriptor (Linux: IFF_TUN | IFF_NO_PI), owned from here on.
    let dev = Arc::new(unsafe { tun_rs::AsyncDevice::from_fd(fd.into_raw_fd()) }.context("the TUN")?);
    let (stack, runner, _, tcp) = StackBuilder::default()
        .enable_tcp(true)
        .enable_udp(false)
        .enable_icmp(false)
        .mtu(MTU)
        .build()
        .context("the userspace stack")?;
    if let Some(runner) = runner {
        tokio::spawn(runner);
    }
    let (mut to_stack, mut from_stack) = stack.split();
    let reader = dev.clone();
    let reading = tokio::spawn(async move {
        let mut buf = vec![0u8; 65536];
        loop {
            let n = reader.recv(&mut buf).await?;
            if to_stack.send(buf[..n].to_vec()).await.is_err() {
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
    let accepting = async {
        while let Some((flow, _, _)) = flows.next().await {
            let daemon = daemon.clone();
            tokio::spawn(async move {
                let (from, to) = (*flow.local_addr(), *flow.remote_addr());
                match daemon.open_addr(to).await {
                    Ok(mut peer) => {
                        tracing::info!(%from, %to, "flow");
                        let mut flow = flow;
                        let _ = tokio::io::copy_bidirectional(&mut flow, &mut peer).await;
                    }
                    Err(e) => tracing::info!(%from, %to, error = %format!("{e:#}"), "flow refused"),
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

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn a_device_by_name_is_linux_only() {
        let e = Device::open(&TunConfig { device: Some("sandhi0".into()), helper: None }).err().unwrap();
        assert!(format!("{e:#}").contains("Linux only"), "{e:#}");
    }
}
