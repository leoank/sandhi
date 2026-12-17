//! The daemon over its control socket, with a fake backend whose peers are local echo
//! servers: what `sandhi connect` and the inbound forwards do, with no network.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sandhi::addresses::Addresses;
use sandhi::backend::{Backend, BoxDatagrams, BoxFuture, BoxIo, Datagrams, Inbound, InboundUdp, Peer, PeerInfo, PeerPath, Probe};
use sandhi::config::{Config, Forward, Protocol};
use sandhi::daemon::{Daemon, bind};
use sandhi::daemon::Lookup;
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
    fn peer_info(&self) -> BoxFuture<'_, io::Result<Vec<PeerInfo>>> {
        let info = |name: &str, online: bool, this: bool, path: PeerPath| PeerInfo {
            name: name.into(),
            online,
            this,
            os: "linux".into(),
            addresses: vec!["100.64.0.9".into()],
            path,
            rx_bytes: 620,
            tx_bytes: 780,
            last_handshake: None,
        };
        Box::pin(async move {
            Ok(vec![
                info("me.tail1234.ts.net", true, true, PeerPath::None),
                info("ghost001.tail1234.ts.net", true, false, PeerPath::Direct { via: "1.2.3.4:41641".into() }),
                info("rogue.tail1234.ts.net", false, false, PeerPath::None),
            ])
        })
    }
    fn probe<'a>(&'a self, host: &'a str, _: Duration) -> BoxFuture<'a, io::Result<Probe>> {
        Box::pin(async move {
            self.dialled.lock().unwrap().push(format!("probe {host}"));
            Ok(if host.starts_with("ghost001.") {
                Probe { latency_ms: Some(3.0), path: PeerPath::Direct { via: "1.2.3.4:41641".into() }, error: None }
            } else {
                Probe { latency_ms: None, path: PeerPath::None, error: Some("no answer".into()) }
            })
        })
    }
    fn peers(&self) -> BoxFuture<'_, io::Result<Option<Vec<Peer>>>> {
        Box::pin(async {
            Ok(Some(vec![
                Peer {
                    name: "ghost001.tail1234.ts.net".into(),
                    online: true,
                    identity: Some("tailnet:home:nGhostCNTRL".into()),
                    tags: vec!["tag:ci".into()],
                },
                Peer { name: "rogue.tail1234.ts.net".into(), online: false, ..Default::default() },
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
    rig_with(forwards, None).await
}

/// The rig with the router's rules given (ADR-0016); without, the default: audit, no rules.
async fn rig_with(forwards: Vec<Forward>, rules: Option<sandhi::rules::Rules>) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("sandhi.sock");
    let config = Config::parse(CONFIG).unwrap();
    let addresses = Addresses::load(&dir.path().join("addresses")).unwrap();
    let mut daemon = Daemon::new(Router::new(&config), addresses).wait_for_join(Duration::from_secs(5));
    if let Some(r) = rules {
        daemon.rules = Arc::new(r);
    }
    let home = Arc::new(Fake { peer: echo("home:").await, udp_peer: udp_echo("home:").await, ..Default::default() });
    daemon.add("home", "fake", forwards).ready(home.clone());
    daemon.add("broken", "fake", vec![]).failed("the auth key was refused".into());
    let slow = daemon.add("slow", "fake", vec![]);
    let listener = bind(&socket).unwrap();
    let daemon = daemon.shared();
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
    let backend = |all: &serde_json::Value, name: &str| all.as_array().unwrap().iter().find(|b| b["name"] == name).unwrap().clone();
    let mut slow = serde_json::Value::Null;
    for _ in 0..50 {
        slow = backend(&sandhi::client::request(&r.socket, "backends").await.unwrap(), "slow");
        if slow["problems"].as_array().is_some_and(|p| !p.is_empty()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        slow["problems"],
        serde_json::json!(["this machine is also rogue.tail5555.ts.net on slow, outside sandhi: leave slow's domains to that client and route only slow.internal to sandhi"])
    );
    let home = backend(&sandhi::client::request(&r.socket, "backends").await.unwrap(), "home");
    assert_eq!(home["problems"], serde_json::json!([]));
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
    tx.send(Inbound { io: Box::new(ours), caller: "rogue (me@github)".into(), identity: None }).await.unwrap();
    assert_eq!(round_trip(&mut caller, "ssh").await, "local:ssh");

    // the peer list is read once the backend is ready
    let mut all = serde_json::Value::Null;
    for _ in 0..50 {
        all = sandhi::client::request(&r.socket, "backends").await.unwrap();
        if !all[1]["peers"].is_null() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let all = all.as_array().unwrap().clone();
    assert_eq!(all.len(), 3, "{all:?}");
    assert_eq!((&all[0]["name"], &all[0]["state"], &all[0]["why"]), (&"broken".into(), &"failed".into(), &"the auth key was refused".into()));
    let home = &all[1];
    assert_eq!((&home["name"], &home["kind"], &home["state"]), (&"home".into(), &"fake".into(), &"ready".into()));
    assert_eq!(home["addresses"], serde_json::json!(["100.64.0.1"]));
    assert_eq!(home["peers"], serde_json::json!({"total": 2, "online": 1}));
    assert_eq!(home["domains"], serde_json::json!(["tail1234.ts.net"]));
    assert_eq!(home["zone"], "home.internal");
    assert_eq!(home["problems"], serde_json::json!(["cannot forward tcp port 9: port 9 is taken"]));
    assert_eq!(home["forwards"][1], serde_json::json!({"port": 9, "protocol": "tcp", "to": "127.0.0.1:9"}));
    assert_eq!((&all[2]["name"], &all[2]["state"]), (&"slow".into(), &"joining".into()));

    // the forwards front end counted the caller and its bytes once the caller left
    drop(caller);
    let mut forwards = serde_json::Value::Null;
    for _ in 0..50 {
        let fes = sandhi::client::request(&r.socket, "frontends").await.unwrap();
        forwards = fes.as_array().unwrap().iter().find(|f| f["name"] == "forwards").unwrap().clone();
        if forwards["counters"]["bytes_in"].as_u64().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(forwards["state"], "running");
    assert_eq!(forwards["counters"]["tcp_callers"], 1);
    assert_eq!(forwards["counters"]["listening"], 1);
    assert_eq!(forwards["counters"]["bytes_in"], 3);
    assert_eq!(forwards["counters"]["bytes_out"], 9);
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
    tx.send(InboundUdp { io: Box::new(ours), caller: "rogue (me@github)".into(), identity: None }).await.unwrap();
    let mut buf = [0u8; 64];
    for msg in ["mosh", "again"] {
        caller.send(msg.as_bytes()).await.unwrap();
        let n = tokio::time::timeout(Duration::from_secs(5), caller.recv(&mut buf)).await.unwrap().unwrap();
        assert_eq!(&buf[..n], format!("local:{msg}").as_bytes());
    }
    let all = sandhi::client::request(&r.socket, "backends").await.unwrap();
    assert_eq!(all[1]["forwards"][0], serde_json::json!({"port": 60001, "protocol": "udp", "to": local}));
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
async fn peers_are_listed_across_backends_with_their_path_and_tun_address() {
    let r = rig(vec![]).await;
    // DNS gives ghost001 its address in the TUN's range
    for _ in 0..50 {
        if matches!(r.daemon.lookup("ghost001.tail1234.ts.net").await, Lookup::Peer { .. }) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let v = sandhi::client::request(&r.socket, "peers").await.unwrap();
    let peers = v["peers"].as_array().unwrap();
    assert_eq!(peers.len(), 3, "{v}");
    let ghost = peers.iter().find(|p| p["name"] == "ghost001.tail1234.ts.net").unwrap();
    assert_eq!(ghost["backend"], "home");
    assert_eq!(ghost["path"], serde_json::json!({"kind": "direct", "via": "1.2.3.4:41641"}));
    assert_eq!(ghost["names"], serde_json::json!(["ghost001.tail1234.ts.net", "ghost001.home.internal"]));
    assert!(ghost["address"].as_str().unwrap().starts_with("198.19."), "{ghost}");
    assert!(peers.iter().any(|p| p["self"] == true && p["address"].is_null()));
    let why: Vec<&str> = v["unavailable"].as_array().unwrap().iter().map(|u| u["backend"].as_str().unwrap()).collect();
    assert_eq!(why, ["broken", "slow"]);
    let e = sandhi::client::request(&r.socket, "peers nowhere").await.unwrap_err();
    assert_eq!(e.to_string(), "no backend nowhere");
}

#[tokio::test]
async fn a_peer_is_found_by_any_of_its_names_or_its_label() {
    let r = rig(vec![]).await;
    for name in ["ghost001.tail1234.ts.net", "ghost001.home.internal", "ghost001.home", "GHOST001"] {
        let v = sandhi::client::request(&r.socket, &format!("peer {name}")).await.unwrap();
        let found: Vec<&str> = v["peers"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
        assert_eq!(found, ["ghost001.tail1234.ts.net"], "{name}");
    }
    let e = sandhi::client::request(&r.socket, "peer nobody").await.unwrap_err();
    assert_eq!(e.to_string(), "no peer nobody");
}

#[tokio::test]
async fn a_ping_probes_until_the_path_is_direct_and_sums_up() {
    let r = rig(vec![]).await;
    let mut lines = Vec::new();
    sandhi::client::ping(&r.socket, "ghost001", 5, |v| lines.push(v.clone())).await.unwrap();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[0]["latency_ms"], 3.0);
    assert_eq!(lines[0]["path"]["kind"], "direct");
    assert_eq!(lines[1], serde_json::json!({"done": true, "peer": "ghost001.tail1234.ts.net", "backend": "home", "answered": 1, "direct": true}));
    let mut lines = Vec::new();
    sandhi::client::ping(&r.socket, "rogue.home.internal", 2, |v| lines.push(v.clone())).await.unwrap();
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert_eq!(lines[2]["answered"], 0);
    assert_eq!(*r.home.dialled.lock().unwrap(), ["probe ghost001.tail1234.ts.net", "probe rogue.tail1234.ts.net", "probe rogue.tail1234.ts.net"]);
    let e = sandhi::client::ping(&r.socket, "nobody", 1, |_| {}).await.unwrap_err();
    assert_eq!(e.to_string(), "no peer nobody");
}

#[tokio::test]
async fn a_second_daemon_on_the_same_socket_is_refused() {
    let r = rig(vec![]).await;
    let e = bind(&r.socket).unwrap_err();
    assert!(e.to_string().contains("already running"), "{e}");
}

#[tokio::test]
async fn own_names_reach_a_peer_on_a_backend_with_no_domains() {
    // as runxi on a machine whose tailscaled is on runxi: sandhi answers <peer>.runxi.internal
    // only, and those names must not depend on the network's domain being configured
    let mut r = rig(vec![]).await;
    let slow = Arc::new(Fake { peer: echo("slow:").await, ..Default::default() });
    r.slow.take().unwrap().ready(slow);
    let mut found = None;
    for _ in 0..50 {
        if let Lookup::Peer { addr, zone } = r.daemon.lookup("ghost001.slow.internal").await {
            found = Some((addr, zone));
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let (_, zone) = found.expect("ghost001.slow.internal has an address");
    assert_eq!(zone, "slow.internal");
    assert!(matches!(r.daemon.lookup("nobody.slow.internal").await, Lookup::NoSuchName { .. }));
    let v = sandhi::client::request(&r.socket, "peer ghost001.slow.internal").await.unwrap();
    let found: Vec<&str> = v["peers"].as_array().unwrap().iter().map(|p| p["backend"].as_str().unwrap()).collect();
    assert_eq!(found, ["slow"]);
}

/// The router's report in `status`, once `key` is among its counters.
async fn router_counters(r: &Rig, key: &str) -> serde_json::Value {
    let mut router = serde_json::Value::Null;
    for _ in 0..100 {
        router = sandhi::client::request(&r.socket, "status").await.unwrap()["router"].clone();
        if router["counters"][key].as_u64().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    router
}

/// Whether a caller with `identity` on the forwarded port 22 reaches the local service: an
/// answer, or the connection closed before any byte.
async fn reaches(r: &Rig, identity: Option<&str>) -> bool {
    let tx = r.home.listeners.lock().unwrap()[&22].clone();
    let (mut caller, ours) = tokio::io::duplex(1024);
    let inbound = Inbound { io: Box::new(ours), caller: "a caller".into(), identity: identity.map(String::from) };
    tx.send(inbound).await.unwrap();
    caller.write_all(b"ssh").await.unwrap();
    let mut buf = [0u8; 64];
    match tokio::time::timeout(Duration::from_secs(2), caller.read(&mut buf)).await {
        Ok(Ok(n)) => n > 0,
        _ => false,
    }
}

fn rules(text: &str) -> sandhi::rules::Rules {
    sandhi::rules::Rules::new(toml::from_str(text).unwrap(), None).unwrap()
}

#[tokio::test]
async fn an_enforcing_router_lets_in_only_whom_its_rules_allow_and_counts_the_rest() {
    let local = echo("local:").await;
    let r = rig_with(
        vec![Forward { port: 22, to: local, protocol: Protocol::Tcp }],
        Some(rules(
            r#"
mode = "enforce"
[machines.rogue]
ids = ["tailnet:home:nRogueCNTRL"]
[[allow]]
direction = "in"
from = ["machine:rogue"]
ports = ["22"]
"#,
        )),
    )
    .await;
    assert!(reaches(&r, Some("tailnet:home:nRogueCNTRL")).await);
    assert!(!reaches(&r, Some("tailnet:home:nStrangerCNTRL")).await, "a stranger is refused");
    assert!(!reaches(&r, None).await, "a caller the network does not name is refused");
    let router = router_counters(&r, "in_refused").await;
    assert_eq!(router["mode"], "enforce");
    assert_eq!((router["machines"].as_u64(), router["allow"].as_u64()), (Some(1), Some(1)));
    // not a front end
    let fes = sandhi::client::request(&r.socket, "frontends").await.unwrap();
    assert!(!fes.as_array().unwrap().iter().any(|f| f["name"] == "router"), "{fes}");
    assert_eq!(router["counters"]["in_allowed"], 1);
    assert_eq!(router["counters"]["in_refused"], 2);
}

#[tokio::test]
async fn a_network_tag_from_the_peer_list_admits_and_audit_lets_a_refusal_through() {
    let local = echo("local:").await;
    let r = rig_with(
        vec![Forward { port: 22, to: local, protocol: Protocol::Tcp }],
        Some(rules("[[allow]]\ndirection = \"in\"\nfrom = [\"net:tag:ci\"]\nports = [\"22\"]\n")),
    )
    .await;
    // audit: a stranger gets through, counted
    assert!(reaches(&r, Some("tailnet:home:nStrangerCNTRL")).await);
    // ghost001's tag:ci, from the backend's peer list, once read
    let mut allowed = serde_json::Value::Null;
    for _ in 0..100 {
        assert!(reaches(&r, Some("tailnet:home:nGhostCNTRL")).await);
        allowed = router_counters(&r, "in_audited").await;
        if allowed["counters"]["in_allowed"].as_u64().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(allowed["mode"], "audit", "{allowed}");
    assert!(allowed["counters"]["in_allowed"].as_u64() >= Some(1), "{allowed}");
    assert!(allowed["counters"]["in_audited"].as_u64() >= Some(1), "{allowed}");
}

#[tokio::test]
async fn an_enforcing_router_lets_this_machine_reach_only_whom_its_rules_allow() {
    let r = rig_with(
        vec![],
        Some(rules(
            r#"
mode = "enforce"
[[allow]]
direction = "out"
to = ["tailnet:home:nGhostCNTRL"]
ports = ["22"]
"#,
        )),
    )
    .await;
    // ghost001's identity comes from the peer list; rogue has none
    let mut s = sandhi::client::connect(&r.socket, "ghost001.home", 22).await.unwrap();
    assert_eq!(round_trip(&mut s, "ssh").await, "home:ssh");
    let e = sandhi::client::connect(&r.socket, "ghost001.home", 443).await.unwrap_err();
    assert!(format!("{e:#}").contains("the router refuses tcp ghost001:443 on home"), "{e:#}");
    let e = sandhi::client::connect(&r.socket, "rogue.home", 22).await.unwrap_err();
    assert!(format!("{e:#}").contains("the router refuses"), "{e:#}");
    let router = router_counters(&r, "out_refused").await;
    assert_eq!(router["counters"]["out_allowed"], 1, "{router}");
    assert_eq!(router["counters"]["out_refused"], 2, "{router}");
}

#[tokio::test]
async fn the_router_is_asked_why_and_changed_at_runtime_through_the_control_socket() {
    let r = rig_with(
        vec![],
        Some(rules(
            r#"
mode = "enforce"
[machines.rogue]
ids = ["tailnet:home:nRogueCNTRL"]
[[allow]]
direction = "in"
from = ["machine:rogue"]
ports = ["22"]
[[allow]]
direction = "out"
to = ["net:tag:ci"]
"#,
        )),
    )
    .await;
    let ask = |line: String| {
        let socket = r.socket.clone();
        async move { sandhi::client::request(&socket, &line).await }
    };
    let why_in = r#"why {"direction":"in","backend":"home","from":"tailnet:home:nRogueCNTRL","port":22}"#;
    let v = ask(why_in.into()).await.unwrap();
    assert_eq!((v["allowed"].as_bool(), v["by"][0].as_str()), (Some(true), Some("allow#1")), "{v}");
    // ghost001 by its name; its tag:ci comes from the peer list once read
    let why_out = r#"why {"direction":"out","to":"ghost001.home","port":443}"#;
    let mut v = serde_json::Value::Null;
    for _ in 0..100 {
        v = ask(why_out.into()).await.unwrap();
        if v["allowed"] == true {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(v["by"][0], "allow#2", "{v}");

    // a local refusal narrows, and is taken back
    let v = ask(r#"deny {"direction":"out","to":["tailnet:home:nGhostCNTRL"],"ports":["443"]}"#.into()).await.unwrap();
    assert_eq!(v["id"], "deny#1");
    let v = ask(why_out.into()).await.unwrap();
    assert_eq!((v["allowed"].as_bool(), v["by"][0].as_str()), (Some(false), Some("deny#1")), "{v}");
    let router = ask("router".into()).await.unwrap();
    assert_eq!(router["local"]["deny"][0]["ports"][0], "443", "{router}");
    let e = ask(r#"deny {"from":["karkinos"]}"#.into()).await.unwrap_err();
    assert!(format!("{e:#}").contains("machine:"), "{e:#}");
    assert_eq!(ask("undeny deny#1".into()).await.unwrap()["ok"], true);
    assert_eq!(ask(why_out.into()).await.unwrap()["allowed"], true);

    // a candidate is tried without being taken, then a config is reloaded
    let candidate = r._dir.path().join("candidate.toml");
    std::fs::write(&candidate, "[router]\nmode = \"enforce\"\n").unwrap();
    let v = ask(format!("try {}", candidate.display())).await.unwrap();
    assert_eq!(v["allow"], 0, "{v}");
    let with = format!(r#"why {{"direction":"in","backend":"home","from":"tailnet:home:nRogueCNTRL","port":22,"with":{:?}}}"#, candidate);
    let v = ask(with).await.unwrap();
    assert_eq!((v["allowed"].as_bool(), v["candidate"].as_bool()), (Some(false), Some(true)), "{v}");
    assert_eq!(ask(why_in.into()).await.unwrap()["allowed"], true, "the rules in force did not change");
    std::fs::write(&candidate, "[router]\nmode = \"audit\"\n").unwrap();
    let v = ask(format!("reload {}", candidate.display())).await.unwrap();
    assert_eq!(v["mode"], "audit", "{v}");
    let v = ask(why_in.into()).await.unwrap();
    assert_eq!((v["allowed"].as_bool(), v["proceeds"].as_bool()), (Some(false), Some(true)), "{v}");
}
