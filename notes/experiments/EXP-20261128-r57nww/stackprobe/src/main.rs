//! EXP-20261128-r57nww: one TUN, one userspace stack, and a stand-in for sandhi's router.
//!
//! `stackprobe --stack ipstack|netstack --tun NAME` attaches an existing Linux TUN
//! (`IFF_TUN|IFF_NO_PI`) and hands its descriptor to tun-rs (`AsyncDevice::from_fd`), as
//! sandhi would with one made by neusis or the darwin helper. The device sits behind two
//! channels, the same for both stacks. Every TCP flow to `<any>:P` is spliced to
//! `127.0.0.1:P`; every UDP datagram to `<any>:P` is sent to `127.0.0.1:P` and the answer
//! written back. Prints `ready` once the stack runs.
use std::io;
use std::os::fd::RawFd;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::mpsc;

const MTU: usize = 1500;
const TUNSETIFF: u64 = 0x4004_54ca;

fn attach(name: &str) -> io::Result<RawFd> {
    // SAFETY: plain libc calls on a descriptor we own; the ifreq buffer outlives the ioctl.
    unsafe {
        let fd = libc::open(c"/dev/net/tun".as_ptr(), libc::O_RDWR | libc::O_CLOEXEC);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut ifreq = [0u8; 40];
        ifreq[..name.len()].copy_from_slice(name.as_bytes());
        ifreq[16..18].copy_from_slice(&(0x0001i16 | 0x1000).to_ne_bytes());
        if libc::ioctl(fd, TUNSETIFF as _, ifreq.as_mut_ptr()) < 0 {
            let e = io::Error::last_os_error();
            libc::close(fd);
            return Err(e);
        }
        Ok(fd)
    }
}

/// The device behind two channels: packets read from it, packets to write to it.
fn pump(dev: Arc<tun_rs::AsyncDevice>) -> (mpsc::Receiver<Vec<u8>>, mpsc::UnboundedSender<Vec<u8>>) {
    let (in_tx, in_rx) = mpsc::channel(1024);
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Vec<u8>>();
    let reader = dev.clone();
    tokio::spawn(async move {
        let mut buf = vec![0u8; 65536];
        loop {
            match reader.recv(&mut buf).await {
                Ok(n) => {
                    if in_tx.send(buf[..n].to_vec()).await.is_err() {
                        break;
                    }
                }
                Err(e) => {
                    eprintln!("tun recv: {e}");
                    break;
                }
            }
        }
    });
    tokio::spawn(async move {
        while let Some(p) = out_rx.recv().await {
            if let Err(e) = dev.send(&p).await {
                eprintln!("tun send: {e}");
            }
        }
    });
    (in_rx, out_tx)
}

/// The channels as the one `AsyncRead + AsyncWrite` ipstack takes, a packet per call.
struct ChanDev {
    rx: mpsc::Receiver<Vec<u8>>,
    tx: mpsc::UnboundedSender<Vec<u8>>,
}

impl AsyncRead for ChanDev {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        match self.rx.poll_recv(cx) {
            Poll::Ready(Some(p)) => {
                let n = p.len().min(buf.remaining());
                buf.put_slice(&p[..n]);
                Poll::Ready(Ok(()))
            }
            Poll::Ready(None) => Poll::Ready(Ok(())),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl AsyncWrite for ChanDev {
    fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        match self.tx.send(buf.to_vec()) {
            Ok(()) => Poll::Ready(Ok(buf.len())),
            Err(_) => Poll::Ready(Err(io::ErrorKind::BrokenPipe.into())),
        }
    }
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

/// What sandhi's router would do with a TCP flow: dial, then splice.
async fn splice<S: AsyncRead + AsyncWrite + Unpin>(mut flow: S, port: u16) {
    match TcpStream::connect(("127.0.0.1", port)).await {
        Ok(mut local) => {
            if let Err(e) = tokio::io::copy_bidirectional(&mut flow, &mut local).await {
                eprintln!("splice :{port}: {e}");
            }
        }
        Err(e) => eprintln!("dial :{port}: {e}"),
    }
}

async fn run_ipstack(in_rx: mpsc::Receiver<Vec<u8>>, out_tx: mpsc::UnboundedSender<Vec<u8>>) -> io::Result<()> {
    let mut config = ipstack::IpStackConfig::default();
    config.mtu(MTU as u16).map_err(io::Error::other)?;
    let mut stack = ipstack::IpStack::new(config, ChanDev { rx: in_rx, tx: out_tx });
    println!("ready");
    loop {
        match stack.accept().await.map_err(io::Error::other)? {
            ipstack::IpStackStream::Tcp(tcp) => {
                let port = tcp.peer_addr().port();
                tokio::spawn(splice(tcp, port));
            }
            ipstack::IpStackStream::Udp(mut udp) => {
                let port = udp.peer_addr().port();
                tokio::spawn(async move {
                    let Ok(sock) = UdpSocket::bind("127.0.0.1:0").await else { return };
                    if sock.connect(("127.0.0.1", port)).await.is_err() {
                        return;
                    }
                    let (mut a, mut b) = (vec![0u8; 65536], vec![0u8; 65536]);
                    loop {
                        tokio::select! {
                            r = udp.read(&mut a) => match r {
                                Ok(0) | Err(_) => break,
                                Ok(n) => { let _ = sock.send(&a[..n]).await; }
                            },
                            r = sock.recv(&mut b) => match r {
                                Ok(n) => if udp.write_all(&b[..n]).await.is_err() { break },
                                Err(_) => break,
                            },
                        }
                    }
                });
            }
            _ => {}
        }
    }
}

async fn run_netstack(mut in_rx: mpsc::Receiver<Vec<u8>>, out_tx: mpsc::UnboundedSender<Vec<u8>>) -> io::Result<()> {
    let (stack, runner, udp, tcp) = netstack_smoltcp::StackBuilder::default()
        .enable_tcp(true)
        .enable_udp(true)
        .enable_icmp(true)
        .mtu(MTU)
        .build()?;
    if let Some(runner) = runner {
        tokio::spawn(runner);
    }
    let (mut sink, mut stream) = stack.split();
    tokio::spawn(async move {
        while let Some(p) = in_rx.recv().await {
            if sink.send(p).await.is_err() {
                break;
            }
        }
    });
    tokio::spawn(async move {
        while let Some(Ok(p)) = stream.next().await {
            let _ = out_tx.send(p);
        }
    });

    let (mut udp_in, mut udp_out) = udp.expect("udp enabled").split();
    tokio::spawn(async move {
        let (tx, mut rx) = mpsc::unbounded_channel::<netstack_smoltcp::udp::UdpMsg>();
        tokio::spawn(async move {
            while let Some(m) = rx.recv().await {
                let _ = udp_out.send(m).await;
            }
        });
        let mut first = true;
        while let Some((data, local, remote)) = udp_in.next().await {
            if first {
                eprintln!("udp: local {local} remote {remote}");
                first = false;
            }
            let tx = tx.clone();
            tokio::spawn(async move {
                let Ok(sock) = UdpSocket::bind("127.0.0.1:0").await else { return };
                if sock.send_to(&data, ("127.0.0.1", remote.port())).await.is_err() {
                    return;
                }
                let mut b = vec![0u8; 65536];
                if let Ok(Ok(n)) = tokio::time::timeout(Duration::from_secs(2), sock.recv(&mut b)).await {
                    let _ = tx.send((b[..n].to_vec(), remote, local));
                }
            });
        }
    });

    let mut listener = tcp.expect("tcp enabled");
    println!("ready");
    while let Some((flow, _, _)) = listener.next().await {
        let port = flow.remote_addr().port();
        tokio::spawn(splice(flow, port));
    }
    Ok(())
}

#[tokio::main]
async fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let arg = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let (Some(stack), Some(tun)) = (arg("--stack"), arg("--tun")) else {
        eprintln!("usage: stackprobe --stack ipstack|netstack --tun NAME");
        std::process::exit(2);
    };
    let fd = attach(&tun)?;
    // SAFETY: `fd` is a TUN descriptor we just opened with IFF_NO_PI, owned from here on.
    let dev = Arc::new(unsafe { tun_rs::AsyncDevice::from_fd(fd)? });
    let (in_rx, out_tx) = pump(dev);
    eprintln!("stackprobe: {stack} on {tun} (fd {fd}), pid {}", std::process::id());
    match stack.as_str() {
        "ipstack" => run_ipstack(in_rx, out_tx).await,
        "netstack" => run_netstack(in_rx, out_tx).await,
        other => Err(io::Error::other(format!("unknown stack {other}"))),
    }
}
