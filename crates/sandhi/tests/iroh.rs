//! The iroh backend (ADR-0014) between real endpoints on loopback, with no relay: `a` and
//! `b` are each other's roster; `c` knows `b` but `b` does not know `c`.

use std::collections::BTreeMap;
use std::time::Duration;

use iroh::SecretKey;
use sandhi::backend::iroh::{IrohBackend, Member, Options};
use sandhi::backend::{Backend, PeerPath};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct Mesh {
    a: IrohBackend,
    b: IrohBackend,
    c: IrohBackend,
}

async fn mesh() -> Mesh {
    let keys: Vec<SecretKey> = (0..3).map(|_| SecretKey::generate()).collect();
    let ids: Vec<_> = keys.iter().map(|k| k.public()).collect();
    // each binds a loopback port of its own; the roster's addresses are filled in once bound
    let start = |name: &str, key: SecretKey, roster: BTreeMap<String, Member>| {
        let opts = Options { name: name.into(), key, relay: None, roster, bind: Some("127.0.0.1:0".parse().unwrap()) };
        IrohBackend::start(opts)
    };
    let member = |i: usize, addrs: Vec<std::net::SocketAddr>| Member { id: ids[i], addrs };
    // b first, as a and c need its address
    let b = start("b", keys[1].clone(), BTreeMap::from([("a".into(), member(0, vec![])), ("b".into(), member(1, vec![]))]))
        .await
        .unwrap();
    let a = start("a", keys[0].clone(), BTreeMap::from([("a".into(), member(0, vec![])), ("b".into(), member(1, b.bound()))]))
        .await
        .unwrap();
    let c = start("c", keys[2].clone(), BTreeMap::from([("b".into(), member(1, b.bound()))])).await.unwrap();
    Mesh { a, b, c }
}

#[tokio::test]
async fn a_tcp_flow_reaches_the_peers_forward_and_a_port_without_one_is_refused() {
    let m = mesh().await;
    let mut inbound = m.b.listen(22).unwrap();
    let server = tokio::spawn(async move {
        let mut call = inbound.recv().await.unwrap();
        let mut buf = [0u8; 5];
        call.io.read_exact(&mut buf).await.unwrap();
        call.io.write_all(&buf.map(|c| c.to_ascii_uppercase())).await.unwrap();
        call.io.shutdown().await.unwrap();
        call.caller
    });
    let mut io = m.a.dial("b", 22).await.unwrap();
    io.write_all(b"hello").await.unwrap();
    let mut back = Vec::new();
    io.read_to_end(&mut back).await.unwrap();
    assert_eq!(back, b"HELLO");
    assert_eq!(server.await.unwrap(), "a");

    let e = m.a.dial("b", 23).await.err().unwrap();
    assert_eq!(e.kind(), std::io::ErrorKind::ConnectionRefused, "{e}");
    let e = m.a.dial("nobody", 22).await.err().unwrap();
    assert_eq!(e.kind(), std::io::ErrorKind::NotFound, "{e}");
}

#[tokio::test]
async fn the_peer_that_was_dialled_can_dial_back_on_the_same_connection() {
    let m = mesh().await;
    let _ = m.b.listen(9).unwrap();
    let mut inbound = m.a.listen(22).unwrap();
    // a dials b first; b then reaches a without a roster address for it
    m.a.ping("b", Duration::from_secs(5)).await.unwrap().expect("an answer");
    let server = tokio::spawn(async move {
        let mut call = inbound.recv().await.unwrap();
        call.io.write_all(b"from a").await.unwrap();
        call.io.shutdown().await.unwrap();
    });
    let mut io = m.b.dial("a", 22).await.unwrap();
    let mut back = Vec::new();
    io.read_to_end(&mut back).await.unwrap();
    assert_eq!(back, b"from a");
    server.await.unwrap();
}

#[tokio::test]
async fn udp_flows_carry_datagrams_both_ways_and_apart() {
    let m = mesh().await;
    let mut inbound = m.b.listen_udp(60001).unwrap();
    tokio::spawn(async move {
        while let Some(call) = inbound.recv().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                loop {
                    let n = call.io.recv(&mut buf).await.unwrap();
                    if n == 0 {
                        return;
                    }
                    call.io.send(&buf[..n]).await.unwrap();
                }
            });
        }
    });
    let one = m.a.dial_udp("b", 60001).await.unwrap();
    let two = m.a.dial_udp("b", 60001).await.unwrap();
    for (flow, msg) in [(&one, &b"one"[..]), (&two, &b"two"[..]), (&one, &b"again"[..])] {
        flow.send(msg).await.unwrap();
        let mut buf = [0u8; 64];
        let n = tokio::time::timeout(Duration::from_secs(5), flow.recv(&mut buf)).await.unwrap().unwrap();
        assert_eq!(&buf[..n], msg);
    }
    let too_big = vec![0u8; 4000];
    assert_eq!(one.send(&too_big).await.err().unwrap().kind(), std::io::ErrorKind::InvalidInput);
}

#[tokio::test]
async fn ping_probe_and_peers_show_the_path_and_traffic() {
    let m = mesh().await;
    let before = m.a.peer_info().await.unwrap();
    let b = before.iter().find(|p| p.name == "b").unwrap();
    assert!(!b.online && b.path == PeerPath::None, "{b:?}");
    assert!(before.iter().any(|p| p.name == "a" && p.this && p.online));

    let rtt = m.a.ping("b", Duration::from_secs(5)).await.unwrap().expect("an answer");
    assert!(rtt < Duration::from_secs(1), "{rtt:?}");
    let probe = m.a.probe("b", Duration::from_secs(5)).await.unwrap();
    assert!(probe.latency_ms.is_some(), "{probe:?}");
    assert!(matches!(&probe.path, PeerPath::Direct { via } if via.starts_with("127.0.0.1:")), "{probe:?}");

    let after = m.a.peer_info().await.unwrap();
    let b = after.iter().find(|p| p.name == "b").unwrap();
    assert!(b.online && b.rx_bytes > 0 && b.tx_bytes > 0, "{b:?}");
    let peers = m.a.peers().await.unwrap().unwrap();
    assert_eq!(peers.iter().map(|p| (p.name.as_str(), p.online)).collect::<Vec<_>>(), [("b", true)]);
    assert!(m.a.describe().starts_with(&m.a.id().to_string()));
}

#[tokio::test]
async fn a_caller_not_in_the_roster_is_refused() {
    let m = mesh().await;
    let _inbound = m.b.listen(22).unwrap();
    assert!(m.c.dial("b", 22).await.is_err());
    assert_eq!(m.c.ping("b", Duration::from_secs(3)).await.unwrap(), None);
}
