//! The DNS server (ADR-0003, ADR-0008): UDP on a loopback port, sent each backend's domains
//! by the system's resolver ([[EXP-20261128-rn6jge]]). A peer's name gets its address in the
//! TUN's range; any other type for it an empty answer, so programs do not try IPv6 and
//! stall; a name not on the backend's list NXDOMAIN, with a short negative TTL, since the
//! list is read again on such a miss and the peer may have just joined. While a backend is
//! joining, or has not been given its list ([[EXP-20261207-k2fgfy]]), such a name gets
//! SERVFAIL, which resolvers retry rather than cache as missing. Names no backend owns
//! are refused, so the resolver asks elsewhere.
//!
//! EDNS0 is answered in kind (systemd-resolved drops to plain UDP without it), and DDR's
//! `_dns.resolver.arpa`, which mDNSResponder asks every server it is given, gets an empty
//! answer: no encrypted DNS here.

use std::net::Ipv4Addr;
use std::sync::Arc;

use hickory_proto::op::{Edns, Message, MessageType, OpCode, ResponseCode};
use hickory_proto::rr::rdata::{A, SOA};
use hickory_proto::rr::{DNSClass, Name, RData, Record, RecordType};
use tokio::net::UdpSocket;

use crate::config::normalise;
use crate::daemon::Daemon;

/// An address answer's TTL: addresses are stable, but a peer that leaves should stop
/// resolving soon.
const TTL: u32 = 60;
/// A negative answer's TTL, and so the SOA's minimum.
const NEGATIVE_TTL: u32 = 5;
/// The UDP payload offered under EDNS0: the size DNS Flag Day 2020 settled on.
const PAYLOAD: u16 = 1232;

/// What the daemon knows of a name.
#[derive(Debug, PartialEq, Eq)]
pub enum Lookup {
    /// No backend owns it as a domain.
    NotOurs,
    /// `zone` is owned by a backend that is not ready or has not been given its peer list
    /// yet, or the name has no address.
    Unavailable { zone: String },
    /// Not on the list of `zone`'s backend.
    NoSuchName { zone: String },
    Peer { zone: String, addr: Ipv4Addr },
}

/// Answers queries on `socket` until it fails.
pub async fn serve(daemon: Arc<Daemon>, socket: UdpSocket) {
    let socket = Arc::new(socket);
    let mut buf = [0u8; 4096];
    loop {
        let (n, from) = match socket.recv_from(&mut buf).await {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!(error = %e, "receiving a DNS query");
                continue;
            }
        };
        let (daemon, socket, query) = (daemon.clone(), socket.clone(), buf[..n].to_vec());
        tokio::spawn(async move {
            let report = daemon.frontends.get("dns");
            report.count("queries");
            match reply(&daemon, &query).await {
                Some(out) => {
                    report.count(match out.get(3).map(|b| b & 0x0f) {
                        Some(0) => "noerror",
                        Some(2) => "servfail",
                        Some(3) => "nxdomain",
                        Some(5) => "refused",
                        _ => "other",
                    });
                    let _ = socket.send_to(&out, from).await;
                }
                None => report.count("dropped"),
            }
        });
    }
}

/// The reply to one query, or None for what is not a query at all.
pub async fn reply(daemon: &Daemon, packet: &[u8]) -> Option<Vec<u8>> {
    let query = Message::from_vec(packet).ok()?;
    if query.metadata.message_type != MessageType::Query {
        return None;
    }
    let mut r = Message::response(query.metadata.id, query.metadata.op_code);
    r.metadata.recursion_desired = query.metadata.recursion_desired;
    r.metadata.recursion_available = true;
    r.queries = query.queries.clone();
    if query.edns.is_some() {
        let mut edns = Edns::new();
        edns.set_max_payload(PAYLOAD);
        r.edns = Some(edns);
    }
    let q = match (query.metadata.op_code, query.queries.as_slice()) {
        (OpCode::Query, [q]) => q,
        (OpCode::Query, _) => return finish(r, ResponseCode::FormErr),
        _ => return finish(r, ResponseCode::NotImp),
    };
    let name = q.name.to_ascii();
    if q.query_class != DNSClass::IN {
        return finish(r, ResponseCode::Refused);
    }
    if normalise(&name) == "_dns.resolver.arpa" {
        return finish(r, ResponseCode::NoError);
    }
    let (code, zone) = match daemon.lookup(&name).await {
        Lookup::NotOurs => return finish(r, ResponseCode::Refused),
        Lookup::Unavailable { .. } => return finish(r, ResponseCode::ServFail),
        Lookup::NoSuchName { zone } => (ResponseCode::NXDomain, zone),
        Lookup::Peer { zone, addr } => {
            if q.query_type == RecordType::A {
                r.add_answer(Record::from_rdata(q.name.clone(), TTL, RData::A(A(addr))));
            }
            (ResponseCode::NoError, zone)
        }
    };
    r.metadata.authoritative = true;
    if r.answers.is_empty() {
        r.add_authority(soa(&zone).ok()?);
    }
    finish(r, code)
}

fn finish(mut r: Message, code: ResponseCode) -> Option<Vec<u8>> {
    r.metadata.response_code = code;
    r.to_vec().ok()
}

/// The zone's SOA, for negative answers: its minimum is the negative TTL.
fn soa(zone: &str) -> Result<Record, hickory_proto::ProtoError> {
    let zone = Name::from_ascii(format!("{zone}."))?;
    let rdata = SOA::new(
        Name::from_ascii("sandhi.")?.append_domain(&zone)?,
        Name::from_ascii("hostmaster.")?.append_domain(&zone)?,
        1,
        3600,
        600,
        86400,
        NEGATIVE_TTL,
    );
    Ok(Record::from_rdata(zone, NEGATIVE_TTL, RData::SOA(rdata)))
}

#[cfg(test)]
mod tests {
    use hickory_proto::op::Query;

    use super::*;
    use crate::addresses::Addresses;
    use crate::backend::fake::{Fake, Reply};
    use crate::config::Config;
    use crate::router::Router;

    struct Rig {
        _dir: tempfile::TempDir,
        daemon: Arc<Daemon>,
        fake: Arc<Fake>,
    }

    fn rig() -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::parse(
            r#"
            [backends.home]
            domains = ["tail1234.ts.net"]
            [backends.home.tailnet]
            [backends.slow]
            domains = ["tail5555.ts.net"]
            [backends.slow.tailnet]
        "#,
        )
        .unwrap();
        let addresses = Addresses::load(&dir.path().join("addresses")).unwrap();
        let mut daemon = Daemon::new(Router::new(&config), addresses);
        let fake = Arc::new(Fake::with(&[("ghost001.tail1234.ts.net", true), ("rogue.tail1234.ts.net", false)]));
        daemon.add("home", "fake", vec![]).ready(fake.clone());
        // its joiner dropped, it stays joining
        let _ = daemon.add("slow", "fake", vec![]);
        Rig { _dir: dir, daemon: Arc::new(daemon), fake }
    }

    fn query(name: &str, t: RecordType, edns: bool) -> Vec<u8> {
        let mut m = Message::query();
        m.metadata.id = 4242;
        m.metadata.recursion_desired = true;
        m.add_query(Query::query(Name::from_ascii(name).unwrap(), t));
        if edns {
            m.edns = Some(Edns::new());
        }
        m.to_vec().unwrap()
    }

    async fn ask(r: &Rig, name: &str, t: RecordType) -> Message {
        Message::from_vec(&reply(&r.daemon, &query(name, t, false)).await.unwrap()).unwrap()
    }

    fn addrs(m: &Message) -> Vec<Ipv4Addr> {
        m.answers.iter().filter_map(|a| if let RData::A(A(ip)) = a.data { Some(ip) } else { None }).collect()
    }

    fn soa_zone(m: &Message) -> String {
        assert_eq!(m.authorities.len(), 1, "{m:?}");
        let a = &m.authorities[0];
        assert!(matches!(a.data, RData::SOA(ref s) if s.minimum == NEGATIVE_TTL) && a.ttl == NEGATIVE_TTL, "{a:?}");
        a.name.to_ascii()
    }

    #[tokio::test]
    async fn a_peer_gets_its_stable_address() {
        let r = rig();
        let m = ask(&r, "ghost001.tail1234.ts.net.", RecordType::A).await;
        assert_eq!((m.metadata.id, m.metadata.message_type, m.metadata.response_code), (4242, MessageType::Response, ResponseCode::NoError));
        assert!(m.metadata.authoritative && m.metadata.recursion_desired);
        assert_eq!(m.queries.len(), 1);
        let ip = addrs(&m);
        assert_eq!(ip.len(), 1);
        assert_eq!(m.answers[0].ttl, TTL);
        assert_eq!(ip[0].octets()[..2], [198, 19]);
        // the same address again, by any spelling, and an offline peer has one too
        assert_eq!(addrs(&ask(&r, "Ghost001.TAIL1234.ts.net.", RecordType::A).await), ip);
        let rogue = addrs(&ask(&r, "rogue.tail1234.ts.net.", RecordType::A).await);
        assert!(rogue.len() == 1 && rogue != ip);
    }

    #[tokio::test]
    async fn other_types_for_a_peer_are_empty_with_the_zones_soa() {
        let r = rig();
        for t in [RecordType::AAAA, RecordType::HTTPS, RecordType::MX] {
            let m = ask(&r, "ghost001.tail1234.ts.net.", t).await;
            assert_eq!(m.metadata.response_code, ResponseCode::NoError);
            assert!(m.answers.is_empty() && m.metadata.authoritative);
            assert_eq!(soa_zone(&m), "tail1234.ts.net.");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_name_not_on_the_list_is_nxdomain_after_reading_it_again() {
        let r = rig();
        let m = ask(&r, "missing.tail1234.ts.net.", RecordType::A).await;
        assert_eq!(m.metadata.response_code, ResponseCode::NXDomain);
        assert_eq!(soa_zone(&m), "tail1234.ts.net.");
        assert!(r.fake.reads() >= 1);
        // the peer joins; past the gap (from the start's read or the miss's, whichever was
        // later) a miss reads the list and finds it
        tokio::time::sleep(2 * crate::peers::MISS_GAP).await;
        r.fake.set(&[("missing.tail1234.ts.net", true)]);
        assert_eq!(ask(&r, "missing.tail1234.ts.net.", RecordType::A).await.metadata.response_code, ResponseCode::NoError);
    }

    #[tokio::test]
    async fn a_peers_own_name_under_internal_gets_the_same_address() {
        let r = rig();
        let real = addrs(&ask(&r, "ghost001.tail1234.ts.net.", RecordType::A).await);
        let m = ask(&r, "ghost001.home.internal.", RecordType::A).await;
        assert_eq!(m.metadata.response_code, ResponseCode::NoError);
        assert_eq!(addrs(&m), real);
        assert_eq!(addrs(&ask(&r, "GHOST001.Home.Internal.", RecordType::A).await), real);
        let m = ask(&r, "ghost001.home.internal.", RecordType::AAAA).await;
        assert!(m.answers.is_empty());
        assert_eq!(soa_zone(&m), "home.internal.");
        for name in ["missing.home.internal.", "a.ghost001.home.internal."] {
            let m = ask(&r, name, RecordType::A).await;
            assert_eq!(m.metadata.response_code, ResponseCode::NXDomain, "{name}");
            assert_eq!(soa_zone(&m), "home.internal.");
        }
        assert_eq!(ask(&r, "home.internal.", RecordType::A).await.metadata.response_code, ResponseCode::Refused);
        assert_eq!(ask(&r, "ghost001.slow.internal.", RecordType::A).await.metadata.response_code, ResponseCode::ServFail);
    }

    #[tokio::test]
    async fn names_not_ours_are_refused_and_a_joining_backend_fails() {
        let r = rig();
        for name in ["example.com.", "ghost001.tail27b080.ts.net.", "ghost001.home.", "tail1234.ts.net."] {
            assert_eq!(ask(&r, name, RecordType::A).await.metadata.response_code, ResponseCode::Refused, "{name}");
        }
        let m = ask(&r, "ghost001.tail5555.ts.net.", RecordType::A).await;
        assert_eq!(m.metadata.response_code, ResponseCode::ServFail);
    }

    #[tokio::test(start_paused = true)]
    async fn a_name_is_not_missing_before_the_list_is_given() {
        let r = rig();
        r.fake.answer(Reply::NotKnown);
        tokio::time::sleep(2 * crate::peers::MISS_GAP).await;
        let m = ask(&r, "missing.tail1234.ts.net.", RecordType::A).await;
        assert_eq!(m.metadata.response_code, ResponseCode::ServFail);
    }

    #[tokio::test]
    async fn ddr_gets_an_empty_answer() {
        let r = rig();
        let m = ask(&r, "_dns.resolver.arpa.", RecordType::SVCB).await;
        assert_eq!(m.metadata.response_code, ResponseCode::NoError);
        assert!(m.answers.is_empty() && m.authorities.is_empty());
    }

    #[tokio::test]
    async fn edns_is_answered_in_kind() {
        let r = rig();
        let with = Message::from_vec(&reply(&r.daemon, &query("ghost001.tail1234.ts.net.", RecordType::A, true)).await.unwrap()).unwrap();
        assert_eq!(with.edns.as_ref().map(|e| e.max_payload()), Some(PAYLOAD));
        assert_eq!(addrs(&with).len(), 1);
        assert!(ask(&r, "ghost001.tail1234.ts.net.", RecordType::A).await.edns.is_none());
    }

    #[tokio::test]
    async fn what_is_not_a_plain_query_is_dropped_or_refused() {
        let r = rig();
        assert_eq!(reply(&r.daemon, b"\x00\x01garbage").await, None);
        let mut m = Message::from_vec(&query("ghost001.tail1234.ts.net.", RecordType::A, false)).unwrap();
        m.metadata.message_type = MessageType::Response;
        assert_eq!(reply(&r.daemon, &m.to_vec().unwrap()).await, None);

        let mut two = Message::from_vec(&query("ghost001.tail1234.ts.net.", RecordType::A, false)).unwrap();
        two.add_query(Query::query(Name::from_ascii("rogue.tail1234.ts.net.").unwrap(), RecordType::A));
        let m = Message::from_vec(&reply(&r.daemon, &two.to_vec().unwrap()).await.unwrap()).unwrap();
        assert_eq!(m.metadata.response_code, ResponseCode::FormErr);

        let mut notify = Message::from_vec(&query("ghost001.tail1234.ts.net.", RecordType::A, false)).unwrap();
        notify.metadata.op_code = OpCode::Notify;
        let m = Message::from_vec(&reply(&r.daemon, &notify.to_vec().unwrap()).await.unwrap()).unwrap();
        assert_eq!(m.metadata.response_code, ResponseCode::NotImp);
    }

    #[tokio::test]
    async fn the_server_answers_over_udp() {
        let r = rig();
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let at = server.local_addr().unwrap();
        tokio::spawn(serve(r.daemon.clone(), server));
        let client = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        client.send_to(&query("ghost001.tail1234.ts.net.", RecordType::A, true), at).await.unwrap();
        let mut buf = [0u8; 1500];
        let n = tokio::time::timeout(std::time::Duration::from_secs(5), client.recv(&mut buf)).await.unwrap().unwrap();
        let m = Message::from_vec(&buf[..n]).unwrap();
        assert_eq!(addrs(&m).len(), 1);
    }
}
