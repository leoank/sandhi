//! A node built in code (ADR-0015), as an embedder uses it: a backend of the test's own, dialled
//! and listened on by name, its control socket, and what the builder refuses.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sandhi::backend::{Backend, BoxDatagrams, BoxFuture, BoxIo, Inbound, InboundUdp, Peer, PeerInfo, Probe};
use sandhi::config::Protocol;
use sandhi::{Error, Node};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

/// Dials every peer at one echo server, recording the names asked for; callers come in
/// through senders the test holds.
#[derive(Default)]
struct Loopback {
    echo: String,
    dialled: Mutex<Vec<String>>,
    listeners: Mutex<HashMap<u16, mpsc::Sender<Inbound>>>,
}

impl Backend for Loopback {
    fn dial<'a>(&'a self, host: &'a str, _: u16) -> BoxFuture<'a, io::Result<BoxIo>> {
        Box::pin(async move {
            self.dialled.lock().unwrap().push(host.to_string());
            Ok(Box::new(TcpStream::connect(&self.echo).await?) as BoxIo)
        })
    }
    fn listen(&self, port: u16) -> io::Result<mpsc::Receiver<Inbound>> {
        let (tx, rx) = mpsc::channel(4);
        self.listeners.lock().unwrap().insert(port, tx);
        Ok(rx)
    }
    fn dial_udp<'a>(&'a self, _: &'a str, _: u16) -> BoxFuture<'a, io::Result<BoxDatagrams>> {
        Box::pin(async { Err(io::Error::other("no udp here")) })
    }
    fn listen_udp(&self, _: u16) -> io::Result<mpsc::Receiver<InboundUdp>> {
        Err(io::Error::other("no udp here"))
    }
    fn ping<'a>(&'a self, _: &'a str, _: Duration) -> BoxFuture<'a, io::Result<Option<Duration>>> {
        Box::pin(async { Ok(Some(Duration::from_millis(7))) })
    }
    fn peer_info(&self) -> BoxFuture<'_, io::Result<Vec<PeerInfo>>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn probe<'a>(&'a self, _: &'a str, _: Duration) -> BoxFuture<'a, io::Result<Probe>> {
        Box::pin(async { Err(io::Error::other("no probing here")) })
    }
    fn this_machine(&self) -> BoxFuture<'_, io::Result<Option<String>>> {
        Box::pin(async { Ok(None) })
    }
    fn peers(&self) -> BoxFuture<'_, io::Result<Option<Vec<Peer>>>> {
        Box::pin(async { Ok(Some(vec![Peer { name: "ghost.tail1234.ts.net".into(), online: true, identity: Some("iroh:ghost".into()), tags: vec![] }])) })
    }
    fn describe(&self) -> String {
        "100.64.0.1".into()
    }
}

/// A server that writes back what it reads.
async fn echo() -> String {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = l.accept().await.unwrap();
            tokio::spawn(async move {
                let mut buf = [0u8; 64];
                let n = s.read(&mut buf).await.unwrap();
                s.write_all(&buf[..n]).await.unwrap();
            });
        }
    });
    addr
}

#[tokio::test]
async fn a_node_dials_by_any_name_its_backend_owns_and_listens_on_that_backend() {
    let dir = tempfile::tempdir().unwrap();
    let home = Arc::new(Loopback { echo: echo().await, ..Default::default() });
    let node = Node::builder()
        .state_dir(dir.path().join("state"))
        .backend("home", home.clone())
        .domain("home", "tail1234.ts.net")
        .start()
        .await
        .unwrap();
    node.ready("home").await.unwrap();
    assert_eq!(node.backends(), ["home"]);

    for name in ["ghost.home", "Ghost.Tail1234.ts.net.", "ghost.home.internal"] {
        let mut io = node.dial(name, 22).await.unwrap();
        io.write_all(b"hi").await.unwrap();
        let mut back = [0u8; 2];
        io.read_exact(&mut back).await.unwrap();
        assert_eq!(&back, b"hi", "{name}");
    }
    assert_eq!(*home.dialled.lock().unwrap(), ["ghost", "ghost.tail1234.ts.net", "ghost"]);
    let e = node.dial("ghost.elsewhere", 22).await.err().unwrap();
    assert_eq!(e.kind(), io::ErrorKind::NotFound, "{e}");
    assert_eq!(node.ping("ghost.home", Duration::from_secs(1)).await.unwrap(), Some(Duration::from_millis(7)));

    let mut inbound = node.listen("home", 8080).await.unwrap();
    let (mine, theirs) = tokio::io::duplex(64);
    let tx = home.listeners.lock().unwrap()[&8080].clone();
    tx.send(Inbound { caller: "ghost".into(), io: Box::new(theirs), identity: None }).await.unwrap();
    assert_eq!(inbound.recv().await.unwrap().caller, "ghost");
    drop(mine);
    let e = node.listen("nowhere", 8080).await.err().unwrap();
    assert_eq!(e.kind(), io::ErrorKind::NotFound, "{e}");
    assert_eq!(node.ready("nowhere").await, Err(Error::NoBackend("nowhere".into())));
}

#[tokio::test]
async fn a_nodes_control_socket_answers_as_the_daemons_does() {
    let dir = tempfile::tempdir().unwrap();
    let home = Arc::new(Loopback { echo: echo().await, ..Default::default() });
    let node = Node::builder()
        .state_dir(dir.path())
        .backend("home", home)
        .forward("home", 22, "127.0.0.1:22", Protocol::Tcp)
        .start()
        .await
        .unwrap();
    let socket = dir.path().join("control.sock");
    let listener = sandhi::bind_control(&socket).unwrap();
    let serving = node.clone();
    let path = socket.clone();
    tokio::spawn(async move { serving.serve_control(listener, &path).await });
    node.ready("home").await.unwrap();
    let backends = sandhi::client::request(&socket, "backends").await.unwrap();
    assert_eq!(backends[0]["name"], "home");
    assert_eq!(backends[0]["state"], "ready");
    assert_eq!(backends[0]["kind"], "custom");
    assert_eq!(backends[0]["forwards"][0]["port"], 22);
    // a second node cannot take a socket one answers on
    assert!(matches!(sandhi::bind_control(&socket), Err(Error::Io(_))));
}

#[tokio::test]
async fn the_builder_refuses_what_does_not_hold_together() {
    let dir = tempfile::tempdir().unwrap();
    let b = || Arc::new(Loopback::default()) as Arc<dyn Backend>;
    let refused = |r: Result<Node, Error>| match r {
        Err(Error::Config(why)) => why,
        Err(e) => panic!("not a config error: {e}"),
        Ok(_) => panic!("started"),
    };
    let why = refused(Node::builder().backend("home", b()).start().await);
    assert!(why.contains("state directory"), "{why}");
    let why = refused(Node::builder().state_dir(dir.path()).domain("home", "x.net").backend("home", b()).start().await);
    assert!(why.contains("home is not a backend"), "{why}");
    let why = refused(Node::builder().state_dir(dir.path()).backend("home", b()).backend("home", b()).start().await);
    assert!(why.contains("added twice"), "{why}");
    let why = refused(
        Node::builder()
            .state_dir(dir.path())
            .backend("a", b())
            .backend("b", b())
            .domain("a", "x.net")
            .domain("b", "X.net.")
            .start()
            .await,
    );
    assert!(why.contains("x.net is owned by both a and b"), "{why}");
    let why = refused(Node::builder().state_dir(dir.path()).backend("Home", b()).start().await);
    assert!(why.contains("lowercase"), "{why}");
}

/// Without the feature, the kind is refused before anything starts; with it, a bad key
/// fails the backend, which `ready` says.
#[tokio::test]
async fn an_iroh_backend_needs_its_feature_and_a_good_key() {
    let dir = tempfile::tempdir().unwrap();
    let iroh = sandhi::Iroh {
        key: sandhi::Secret::Value("not a key".into()),
        relay: "https://relay.example.net/".into(),
        peers: Default::default(),
    };
    let started = Node::builder().state_dir(dir.path()).iroh("mesh", iroh).start().await;
    if cfg!(feature = "iroh") {
        let node = started.unwrap();
        match node.ready("mesh").await {
            Err(Error::Failed { backend, why }) => assert!(backend == "mesh" && why.contains("the key"), "{why}"),
            other => panic!("{:?}", other.err()),
        }
        let e = node.dial("rogue.mesh", 22).await.err().unwrap();
        assert_eq!(e.kind(), io::ErrorKind::NotConnected, "{e}");
    } else {
        assert!(matches!(started, Err(Error::Config(why)) if why.contains("without the `iroh` feature")));
    }
}

#[tokio::test]
async fn a_dial_the_rules_refuse_is_permission_denied() {
    let dir = tempfile::tempdir().unwrap();
    let home = Arc::new(Loopback { echo: echo().await, ..Default::default() });
    let rules: sandhi::rules::RouterConfig = toml::from_str("mode = \"enforce\"").unwrap();
    let node = Node::builder().state_dir(dir.path()).backend("home", home).router(rules).start().await.unwrap();
    let e = node.dial("ghost.home", 22).await.err().unwrap();
    assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}");
    assert_eq!(node.status()["router"]["counters"]["out_refused"], 1);
}

/// A caller on `backend`'s port 22 with `identity`: whether its bytes come back.
async fn through(b: &Loopback, identity: &str) -> bool {
    let tx = b.listeners.lock().unwrap()[&22].clone();
    let (mut mine, theirs) = tokio::io::duplex(64);
    tx.send(Inbound { caller: identity.into(), io: Box::new(theirs), identity: Some(identity.into()) }).await.unwrap();
    mine.write_all(b"hi").await.unwrap();
    let mut back = [0u8; 2];
    matches!(tokio::time::timeout(Duration::from_secs(2), mine.read_exact(&mut back)).await, Ok(Ok(_)))
}

#[tokio::test]
async fn a_forward_to_a_name_another_backend_owns_bridges_them_by_policy() {
    let dir = tempfile::tempdir().unwrap();
    let a = Arc::new(Loopback { echo: echo().await, ..Default::default() });
    let b = Arc::new(Loopback { echo: echo().await, ..Default::default() });
    let rules: sandhi::rules::RouterConfig = toml::from_str(
        r#"
mode = "enforce"
[[allow]]
direction = "across"
backend = "a"
to_backend = "b"
from = ["iroh:caller"]
to = ["iroh:ghost"]
ports = ["22"]
"#,
    )
    .unwrap();
    let node = Node::builder()
        .state_dir(dir.path())
        .backend("a", a.clone())
        .backend("b", b.clone())
        .forward("a", 22, "ghost.b:22", Protocol::Tcp)
        .router(rules)
        .start()
        .await
        .unwrap();
    node.ready("a").await.unwrap();
    node.ready("b").await.unwrap();
    let mut waited = 0;
    while !a.listeners.lock().unwrap().contains_key(&22) && waited < 100 {
        tokio::time::sleep(Duration::from_millis(10)).await;
        waited += 1;
    }
    assert!(through(&a, "iroh:caller").await, "the allowed caller is carried to b");
    assert_eq!(*b.dialled.lock().unwrap(), ["ghost"]);
    assert!(!through(&a, "iroh:stranger").await, "a stranger is not");
    let counters = &node.status()["router"]["counters"];
    assert_eq!((counters["across_allowed"].as_u64(), counters["across_refused"].as_u64()), (Some(1), Some(1)), "{counters}");
}

#[tokio::test]
async fn a_forward_back_into_its_own_backend_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let a = Arc::new(Loopback::default());
    let r = Node::builder().state_dir(dir.path()).backend("a", a).forward("a", 22, "ghost.a:22", Protocol::Tcp).start().await;
    assert!(matches!(r, Err(Error::Config(why)) if why.contains("points back into a")));
}

#[tokio::test]
async fn an_embedder_gives_rules_in_code_and_changes_them_on_a_running_node() {
    let dir = tempfile::tempdir().unwrap();
    let home = Arc::new(Loopback { echo: echo().await, ..Default::default() });
    let allow_ghost = sandhi::rules::RouterConfig {
        mode: sandhi::rules::Mode::Enforce,
        allow: vec![sandhi::rules::Entry {
            direction: Some(sandhi::rules::Direction::Out),
            to: vec!["iroh:ghost".into()],
            ..Default::default()
        }],
        ..Default::default()
    };
    let node = Node::builder().state_dir(dir.path()).backend("home", home).router(allow_ghost.clone()).start().await.unwrap();
    // ghost's identity comes from the backend's peer list
    let mut dialled = node.dial("ghost.home", 22).await;
    for _ in 0..100 {
        if dialled.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
        dialled = node.dial("ghost.home", 22).await;
    }
    assert!(dialled.is_ok(), "{:?}", dialled.err());

    // a refusal of the embedder's own, kept in the node's state directory
    let id = node
        .rules()
        .deny(sandhi::rules::Entry { to: vec!["iroh:ghost".into()], ports: vec!["22".into()], ..Default::default() })
        .unwrap();
    assert_eq!(node.dial("ghost.home", 22).await.err().unwrap().kind(), io::ErrorKind::PermissionDenied);
    assert!(node.dial("ghost.home", 23).await.is_ok());
    assert!(dir.path().join("router-local.json").exists());
    node.rules().undeny(&id).unwrap();
    assert!(node.dial("ghost.home", 22).await.is_ok());

    // a new base, tried first, then taken
    let none = sandhi::rules::RouterConfig { mode: sandhi::rules::Mode::Enforce, ..Default::default() };
    let flow = sandhi::rules::Flow::Out {
        backend: "home".into(),
        user: sandhi::rules::local_user().unwrap(),
        peer: "iroh:ghost".into(),
        port: 22,
        protocol: Protocol::Tcp,
    };
    assert!(!node.rules().candidate(none.clone()).unwrap().decide(&flow).allowed);
    assert!(node.rules().decide(&flow).allowed, "trying it changed nothing");
    node.rules().set_base(none).unwrap();
    assert_eq!(node.dial("ghost.home", 22).await.err().unwrap().kind(), io::ErrorKind::PermissionDenied);
}
