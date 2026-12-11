//! The daemon over its control socket, with a fake backend whose peers are local echo
//! servers: what `sandhi connect` and the inbound forwards do, with no network.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sandhi::addresses::Addresses;
use sandhi::backend::{Backend, BoxDatagrams, BoxFuture, BoxIo, Datagrams, Inbound, InboundUdp, Peer};
use sandhi::config::{Config, Forward, Protocol};
use sandhi::daemon::{Daemon, bind};
use sandhi::dns::Lookup;
use sandhi::router::Router;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::mpsc;

/// A server that writes back what it reads, prefixed with its tag.
async fn echo(tag: &'static str) -> String {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = l.accept().await.unwrap();
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                while let Ok(n) = s.read(&mut buf).await {
                    if n == 0 {
                        return;
                    }
                    let mut out = tag.as_bytes().to_vec();
                    out.extend_from_slice(&buf[..n]);
                    s.write_all(&out).await.unwrap();
                }
            });
        }
    });
    addr
}

/// The same over UDP: each datagram back, prefixed with the tag.
async fn udp_echo(tag: &'static str) -> String {
    let s = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let addr = s.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        let mut buf = [0u8; 1024];
        loop {
            let (n, from) = s.recv_from(&mut buf).await.unwrap();
            let mut out = tag.as_bytes().to_vec();
            out.extend_from_slice(&buf[..n]);
            s.send_to(&out, from).await.unwrap();
        }
    });
    addr
}

/// A connected UDP socket as a backend's datagrams.
struct Udp(UdpSocket);

impl Datagrams for Udp {
    fn send<'a>(&'a self, b: &'a [u8]) -> BoxFuture<'a, io::Result<usize>> {
        Box::pin(self.0.send(b))
    }
    fn recv<'a>(&'a self, b: &'a mut [u8]) -> BoxFuture<'a, io::Result<usize>> {
        Box::pin(self.0.recv(b))
    }
}

/// One end of an in-memory datagram pair; 0 once the other end is dropped.
struct Chan {
    tx: mpsc::Sender<Vec<u8>>,
    rx: tokio::sync::Mutex<mpsc::Receiver<Vec<u8>>>,
}

fn chan_pair() -> (Chan, Chan) {
    let (a, b) = (mpsc::channel(16), mpsc::channel(16));
    (Chan { tx: a.0, rx: tokio::sync::Mutex::new(b.1) }, Chan { tx: b.0, rx: tokio::sync::Mutex::new(a.1) })
}

impl Datagrams for Chan {
    fn send<'a>(&'a self, b: &'a [u8]) -> BoxFuture<'a, io::Result<usize>> {
        Box::pin(async move { self.tx.send(b.to_vec()).await.map(|_| b.len()).map_err(io::Error::other) })
    }
    fn recv<'a>(&'a self, b: &'a mut [u8]) -> BoxFuture<'a, io::Result<usize>> {
        Box::pin(async move {
            match self.rx.lock().await.recv().await {
                Some(d) => {
                    b[..d.len()].copy_from_slice(&d);
                    Ok(d.len())
                }
                None => Ok(0),
            }
        })
    }
}

/// Dials every peer at one echo server and records the names it was asked for; its
/// callers come in through senders the test holds.
#[derive(Default)]
struct Fake {
    peer: String,
    udp_peer: String,
    dialled: Mutex<Vec<String>>,
    listeners: Mutex<HashMap<u16, mpsc::Sender<Inbound>>>,
    udp_listeners: Mutex<HashMap<u16, mpsc::Sender<InboundUdp>>>,
    /// What `this_machine` says.
    this_machine: Option<String>,
}

impl Backend for Fake {
    fn dial<'a>(&'a self, host: &'a str, port: u16) -> BoxFuture<'a, io::Result<BoxIo>> {
        Box::pin(async move {
            self.dialled.lock().unwrap().push(format!("{host}:{port}"));
            Ok(Box::new(TcpStream::connect(&self.peer).await?) as BoxIo)
        })
    }
    fn listen(&self, port: u16) -> io::Result<mpsc::Receiver<Inbound>> {
        if port == 9 {
            return Err(io::Error::other("port 9 is taken"));
        }
        let (tx, rx) = mpsc::channel(4);
        self.listeners.lock().unwrap().insert(port, tx);
        Ok(rx)
    }
    fn dial_udp<'a>(&'a self, host: &'a str, port: u16) -> BoxFuture<'a, io::Result<BoxDatagrams>> {
        Box::pin(async move {
            self.dialled.lock().unwrap().push(format!("udp {host}:{port}"));
            let s = UdpSocket::bind("127.0.0.1:0").await?;
            s.connect(&self.udp_peer).await?;
            Ok(Box::new(Udp(s)) as BoxDatagrams)
        })
    }
    fn listen_udp(&self, port: u16) -> io::Result<mpsc::Receiver<InboundUdp>> {
        let (tx, rx) = mpsc::channel(4);
        self.udp_listeners.lock().unwrap().insert(port, tx);
        Ok(rx)
    }
    fn ping<'a>(&'a self, host: &'a str, _: Duration) -> BoxFuture<'a, io::Result<Option<Duration>>> {
        Box::pin(async move {
            self.dialled.lock().unwrap().push(format!("ping {host}"));
            Ok(host.starts_with("ghost001.").then_some(Duration::from_millis(3)))
        })
    }
    fn this_machine(&self) -> BoxFuture<'_, io::Result<Option<String>>> {
        Box::pin(async { Ok(self.this_machine.clone()) })
    }
    fn peers(&self) -> BoxFuture<'_, io::Result<Option<Vec<Peer>>>> {
        Box::pin(async {
            Ok(Some(vec![
                Peer { name: "ghost001.tail1234.ts.net".into(), online: true },
                Peer { name: "rogue.tail1234.ts.net".into(), online: false },
            ]))
        })
    }
    fn describe(&self) -> String {
        "100.64.0.1".into()
    }
}

const CONFIG: &str = r#"
    [backends.home]
    domains = ["tail1234.ts.net"]
    [backends.home.tailnet]
    [backends.slow.tailnet]
    [backends.broken.tailnet]
"#;

struct Rig {
    _dir: tempfile::TempDir,
    daemon: Arc<Daemon>,
    socket: std::path::PathBuf,
    home: Arc<Fake>,
    slow: Option<sandhi::daemon::Joiner>,
}

async fn rig(forwards: Vec<Forward>) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("sandhi.sock");
    let config = Config::parse(CONFIG).unwrap();
    let addresses = Addresses::load(&dir.path().join("addresses")).unwrap();
    let mut daemon = Daemon::new(Router::new(&config), addresses).wait_for_join(Duration::from_secs(5));
    let home = Arc::new(Fake { peer: echo("home:").await, udp_peer: udp_echo("home:").await, ..Default::default() });
    daemon.add("home", "fake", forwards).ready(home.clone());
    daemon.add("broken", "fake", vec![]).failed("the auth key was refused".into());
    let slow = daemon.add("slow", "fake", vec![]);
    let listener = bind(&socket).unwrap();
    let daemon = Arc::new(daemon);
    tokio::spawn(daemon.clone().serve(listener));
    Rig { _dir: dir, daemon, socket, home, slow: Some(slow) }
}

async fn round_trip(s: &mut (impl AsyncReadExt + AsyncWriteExt + Unpin), msg: &str) -> String {
    s.write_all(msg.as_bytes()).await.unwrap();
    let mut buf = [0u8; 1024];
    let n = s.read(&mut buf).await.unwrap();
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

#[tokio::test]
async fn connect_reaches_the_peer_through_the_backend_that_owns_the_name() {
    let r = rig(vec![]).await;
    let mut s = sandhi::client::connect(&r.socket, "ghost001.home", 22).await.unwrap();
    assert_eq!(round_trip(&mut s, "hello").await, "home:hello");
    let mut s = sandhi::client::connect(&r.socket, "Ghost001.Tail1234.ts.net.", 443).await.unwrap();
    assert_eq!(round_trip(&mut s, "again").await, "home:again");
    assert_eq!(*r.home.dialled.lock().unwrap(), ["ghost001:22", "ghost001.tail1234.ts.net:443"]);
}

#[tokio::test]
async fn a_name_no_backend_owns_and_a_failed_backend_are_refused_with_why() {
    let r = rig(vec![]).await;
    let e = sandhi::client::connect(&r.socket, "example.com", 22).await.unwrap_err();
    assert_eq!(e.to_string(), "no backend owns example.com");
    let e = sandhi::client::connect(&r.socket, "x.broken", 22).await.unwrap_err();
    assert_eq!(e.to_string(), "broken failed: the auth key was refused");
}

#[tokio::test]
async fn a_connect_waits_for_a_backend_still_joining() {
    let mut r = rig(vec![]).await;
    let socket = r.socket.clone();
    let pending = tokio::spawn(async move { sandhi::client::connect(&socket, "x.slow", 22).await });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!pending.is_finished());
    let slow = Arc::new(Fake { peer: echo("slow:").await, ..Default::default() });
    r.slow.take().unwrap().ready(slow);
    let mut s = pending.await.unwrap().unwrap();
    assert_eq!(round_trip(&mut s, "hi").await, "slow:hi");
}

#[tokio::test]
async fn a_machine_on_the_network_outside_sandhi_is_told_to_route_only_internal() {
    let mut r = rig(vec![]).await;
    let slow = Arc::new(Fake { peer: echo("slow:").await, this_machine: Some("rogue.tail5555.ts.net".into()), ..Default::default() });
    r.slow.take().unwrap().ready(slow);
    let mut line = String::new();
    for _ in 0..50 {
        let status = sandhi::client::status(&r.socket).await.unwrap();
        line = status.lines().find(|l| l.starts_with("slow ")).unwrap().to_string();
        if line.contains("outside sandhi") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        line.contains("(this machine is also rogue.tail5555.ts.net on slow, outside sandhi: leave slow's domains to that client and route only slow.internal to sandhi)"),
        "{line}"
    );
    let home = sandhi::client::status(&r.socket).await.unwrap();
    assert!(!home.lines().find(|l| l.starts_with("home ")).unwrap().contains("outside sandhi"), "{home}");
}

#[tokio::test]
async fn a_caller_on_a_forwarded_port_reaches_the_local_service() {
    let local = echo("local:").await;
    let r = rig(vec![
        Forward { port: 22, to: local, protocol: Protocol::Tcp },
        Forward { port: 9, to: "127.0.0.1:9".into(), protocol: Protocol::Tcp },
    ])
    .await;
    let tx = r.home.listeners.lock().unwrap()[&22].clone();
    let (mut caller, ours) = tokio::io::duplex(1024);
    tx.send(Inbound { io: Box::new(ours), caller: "rogue (me@github)".into() }).await.unwrap();
    assert_eq!(round_trip(&mut caller, "ssh").await, "local:ssh");

    // the peer list is read once the backend is ready
    let mut status = String::new();
    for _ in 0..50 {
        status = sandhi::client::status(&r.socket).await.unwrap();
        if status.contains("peers") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let lines: Vec<&str> = status.lines().collect();
    assert_eq!(lines.len(), 3, "{status}");
    assert_eq!(lines[0], "broken fake failed: the auth key was refused");
    assert!(
        lines[1].starts_with("home fake ready 100.64.0.1 2 peers (1 online) (cannot forward tcp port 9: port 9 is taken) forwards 22->127.0.0.1:"),
        "{status}"
    );
    assert!(lines[1].ends_with(",9->127.0.0.1:9"), "{status}");
    assert_eq!(lines[2], "slow fake joining");
}

#[tokio::test]
async fn a_flow_to_a_peers_address_reaches_that_peer() {
    let r = rig(vec![]).await;
    let mut addr = None;
    for _ in 0..50 {
        if let Lookup::Peer { addr: a, .. } = r.daemon.lookup("ghost001.tail1234.ts.net").await {
            addr = Some(a);
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let addr = addr.expect("DNS gives ghost001 an address");
    let mut s = r.daemon.open_addr((addr, 443).into()).await.unwrap();
    assert_eq!(round_trip(&mut s, "tun").await, "home:tun");
    assert_eq!(*r.home.dialled.lock().unwrap(), ["ghost001.tail1234.ts.net:443"]);

    let e = r.daemon.open_addr(([198, 19, 0, 9], 443).into()).await.err().unwrap();
    assert!(e.to_string().contains("given to no peer"), "{e}");
}

#[tokio::test]
async fn a_udp_caller_on_a_forwarded_port_reaches_the_local_service() {
    let local = udp_echo("local:").await;
    let r = rig(vec![Forward { port: 60001, to: local.clone(), protocol: Protocol::Udp }]).await;
    let tx = r.home.udp_listeners.lock().unwrap()[&60001].clone();
    let (caller, ours) = chan_pair();
    tx.send(InboundUdp { io: Box::new(ours), caller: "rogue (me@github)".into() }).await.unwrap();
    let mut buf = [0u8; 64];
    for msg in ["mosh", "again"] {
        caller.send(msg.as_bytes()).await.unwrap();
        let n = tokio::time::timeout(Duration::from_secs(5), caller.recv(&mut buf)).await.unwrap().unwrap();
        assert_eq!(&buf[..n], format!("local:{msg}").as_bytes());
    }
    let status = sandhi::client::status(&r.socket).await.unwrap();
    assert!(status.contains(&format!("forwards 60001/udp->{local}")), "{status}");
}

#[tokio::test]
async fn a_udp_flow_to_a_peers_address_reaches_that_peer() {
    let r = rig(vec![]).await;
    let mut addr = None;
    for _ in 0..50 {
        if let Lookup::Peer { addr: a, .. } = r.daemon.lookup("ghost001.tail1234.ts.net").await {
            addr = Some(a);
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let d = r.daemon.open_addr_udp((addr.unwrap(), 60001).into()).await.unwrap();
    d.send(b"udp").await.unwrap();
    let mut buf = [0u8; 64];
    let n = tokio::time::timeout(Duration::from_secs(5), d.recv(&mut buf)).await.unwrap().unwrap();
    assert_eq!(&buf[..n], b"home:udp");
    assert_eq!(*r.home.dialled.lock().unwrap(), ["udp ghost001.tail1234.ts.net:60001"]);
    let e = r.daemon.open_addr_udp(([198, 19, 0, 9], 53).into()).await.err().unwrap();
    assert!(e.to_string().contains("given to no peer"), "{e}");
}

#[tokio::test]
async fn a_ping_to_a_peers_address_is_that_peers_ping_through_its_backend() {
    let r = rig(vec![]).await;
    let mut addrs = Vec::new();
    for name in ["ghost001.tail1234.ts.net", "rogue.tail1234.ts.net"] {
        for _ in 0..50 {
            if let Lookup::Peer { addr, .. } = r.daemon.lookup(name).await {
                addrs.push(addr);
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    assert_eq!(r.daemon.ping_addr(addrs[0]).await.unwrap(), Some(Duration::from_millis(3)));
    assert_eq!(r.daemon.ping_addr(addrs[1]).await.unwrap(), None, "no answer");
    assert_eq!(
        *r.home.dialled.lock().unwrap(),
        ["ping ghost001.tail1234.ts.net", "ping rogue.tail1234.ts.net"]
    );
    let e = r.daemon.ping_addr([198, 19, 0, 9].into()).await.err().unwrap();
    assert!(e.to_string().contains("given to no peer"), "{e}");
}

#[tokio::test]
async fn a_second_daemon_on_the_same_socket_is_refused() {
    let r = rig(vec![]).await;
    let e = bind(&r.socket).unwrap_err();
    assert!(e.to_string().contains("already running"), "{e}");
}
