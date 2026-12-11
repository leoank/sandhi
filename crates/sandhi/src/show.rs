//! How the CLI prints the daemon's JSON for a person (ADR-0013); `--json` prints it as it
//! came instead. Each function takes what one request answered and gives the text.

use serde_json::Value;

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// Bytes as a person reads them: `812 B`, `4.2 KiB`, `1.3 GiB`.
pub fn bytes(n: u64) -> String {
    let units = ["B", "KiB", "MiB", "GiB", "TiB"];
    let (mut v, mut u) = (n as f64, 0);
    while v >= 1024.0 && u < units.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 { format!("{n} B") } else { format!("{v:.1} {}", units[u]) }
}

/// Rows as columns, each as wide as its widest cell, two spaces apart.
fn table(rows: &[Vec<String>]) -> String {
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..cols).map(|c| rows.iter().filter_map(|r| r.get(c)).map(|x| x.chars().count()).max().unwrap_or(0)).collect();
    let mut out = String::new();
    for r in rows {
        let line: Vec<String> = r.iter().enumerate().map(|(c, x)| format!("{x:<w$}", w = widths[c])).collect();
        out += line.join("  ").trim_end();
        out.push('\n');
    }
    out
}

/// A path as one cell: `direct 1.2.3.4:41641`, `relay derp iad`, `-`.
fn path(p: &Value) -> String {
    match s(&p["kind"]) {
        "direct" => format!("direct {}", s(&p["via"])),
        "relay" => format!("relay {}", s(&p["via"])),
        _ => "-".into(),
    }
}

fn counters(c: &Value) -> String {
    let parts: Vec<String> = c.as_object().into_iter().flatten().map(|(k, v)| {
        let n = v.as_u64().unwrap_or(0);
        if k.starts_with("bytes") { format!("{k} {}", bytes(n)) } else { format!("{k} {n}") }
    }).collect();
    parts.join(", ")
}

fn backend_state(b: &Value) -> String {
    match s(&b["state"]) {
        "ready" => {
            let mut x = format!("ready {}", list(&b["addresses"]).iter().map(s).collect::<Vec<_>>().join(","));
            if let (Some(t), Some(o)) = (b["peers"]["total"].as_u64(), b["peers"]["online"].as_u64()) {
                x += &format!(" {t} peers ({o} online)");
            }
            x
        }
        "failed" => format!("failed: {}", s(&b["why"])),
        st => st.to_string(),
    }
}

fn frontend_state(f: &Value) -> String {
    match s(&f["state"]) {
        "failed" => format!("failed: {}", s(&f["why"])),
        st => st.to_string(),
    }
}

/// `sandhi status`: a line per backend and per front end.
pub fn status(v: &Value) -> String {
    let mut rows = vec![vec!["BACKEND".into(), "KIND".into(), "STATE".into(), "PROBLEMS".into()]];
    for b in list(&v["backends"]) {
        rows.push(vec![s(&b["name"]).into(), s(&b["kind"]).into(), backend_state(b), list(&b["problems"]).len().to_string()]);
    }
    let mut out = table(&rows);
    out.push('\n');
    let mut rows = vec![vec!["FRONTEND".into(), "STATE".into(), "DETAIL".into()]];
    for f in list(&v["frontends"]) {
        rows.push(vec![s(&f["name"]).into(), frontend_state(f), s(&f["detail"]).into()]);
    }
    out + &table(&rows)
}

/// `sandhi backends`: each backend in full.
pub fn backends(v: &Value) -> String {
    let mut out = String::new();
    for b in list(v) {
        out += &format!("{} ({}) {}\n", s(&b["name"]), s(&b["kind"]), backend_state(b));
        out += &format!("  domains    {}\n", list(&b["domains"]).iter().map(s).collect::<Vec<_>>().join(", "));
        out += &format!("  own names  <peer>.{}\n", s(&b["zone"]));
        let forwards: Vec<String> = list(&b["forwards"]).iter().map(|f| {
            let udp = if s(&f["protocol"]) == "udp" { "/udp" } else { "" };
            format!("{}{udp} -> {}", f["port"], s(&f["to"]))
        }).collect();
        if !forwards.is_empty() {
            out += &format!("  forwards   {}\n", forwards.join(", "));
        }
        for p in list(&b["problems"]) {
            out += &format!("  problem    {}\n", s(p));
        }
    }
    out
}

/// `sandhi peers`: a row per machine across backends, online ones first.
pub fn peers(v: &Value) -> String {
    let mut ps: Vec<&Value> = list(&v["peers"]).iter().collect();
    ps.sort_by_key(|p| (s(&p["backend"]).to_string(), p["self"] != true, p["online"] != true, s(&p["name"]).to_string()));
    let mut rows = vec![["PEER", "BACKEND", "STATUS", "PATH", "RX", "TX", "ADDRESS"].map(String::from).to_vec()];
    for p in ps {
        let status = if p["self"] == true { "self" } else if p["online"] == true { "online" } else { "offline" };
        rows.push(vec![
            s(&p["name"]).split('.').next().unwrap_or_default().into(),
            s(&p["backend"]).into(),
            status.into(),
            path(&p["path"]),
            bytes(p["rx_bytes"].as_u64().unwrap_or(0)),
            bytes(p["tx_bytes"].as_u64().unwrap_or(0)),
            p["address"].as_str().unwrap_or("-").into(),
        ]);
    }
    let mut out = table(&rows);
    for u in list(&v["unavailable"]) {
        out += &format!("{}: {}\n", s(&u["backend"]), s(&u["why"]));
    }
    out
}

/// `sandhi peer <name>`: each machine the name means, in full.
pub fn peer(v: &Value) -> String {
    let mut out = String::new();
    for p in list(&v["peers"]) {
        let status = if p["self"] == true { "this machine's dutavas" } else if p["online"] == true { "online" } else { "offline" };
        out += &format!("{} on {}, {status}\n", s(&p["name"]), s(&p["backend"]));
        out += &format!("  names      {}\n", list(&p["names"]).iter().map(s).collect::<Vec<_>>().join(", "));
        out += &format!("  addresses  {}\n", list(&p["addresses"]).iter().map(s).collect::<Vec<_>>().join(", "));
        if let Some(a) = p["address"].as_str() {
            out += &format!("  via TUN    {a}\n");
        }
        if !s(&p["os"]).is_empty() {
            out += &format!("  os         {}\n", s(&p["os"]));
        }
        out += &format!("  path       {}\n", match path(&p["path"]).as_str() {
            "-" => "none yet: nothing sent (`sandhi ping` makes one)".to_string(),
            x => x.to_string(),
        });
        out += &format!(
            "  traffic    {} in, {} out\n",
            bytes(p["rx_bytes"].as_u64().unwrap_or(0)),
            bytes(p["tx_bytes"].as_u64().unwrap_or(0))
        );
        out += &format!("  handshake  {}\n", p["last_handshake"].as_str().unwrap_or("never"));
    }
    out
}

/// One `sandhi ping` line: a probe, or the summing up.
pub fn ping_line(v: &Value) -> String {
    let peer = s(&v["peer"]).split('.').next().unwrap_or_default().to_string();
    if v["done"] == true {
        let answered = v["answered"].as_u64().unwrap_or(0);
        return match (answered, v["direct"] == true) {
            (0, _) => format!("{peer}: no answer"),
            (_, true) => format!("{peer}: direct"),
            (n, false) => format!("{peer}: {n} answered, not direct yet"),
        };
    }
    match (v["latency_ms"].as_f64(), v["error"].as_str()) {
        (Some(ms), _) => format!("pong from {peer} via {} in {ms:.1} ms", path(&v["path"]).trim_start_matches("relay ")),
        (None, Some(e)) => format!("no answer from {peer}: {e}"),
        (None, None) => format!("no answer from {peer}"),
    }
}

/// `sandhi frontends`: each front end, its state, detail and counters.
pub fn frontends(v: &Value) -> String {
    let mut out = String::new();
    for f in list(v) {
        out += &format!("{} {}", s(&f["name"]), frontend_state(f));
        if !s(&f["detail"]).is_empty() {
            out += &format!(" {}", s(&f["detail"]));
        }
        out.push('\n');
        let c = counters(&f["counters"]);
        if !c.is_empty() {
            out += &format!("  {c}\n");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn bytes_read_as_a_person_reads_them() {
        assert_eq!(bytes(812), "812 B");
        assert_eq!(bytes(4300), "4.2 KiB");
        assert_eq!(bytes(1_395_864_371), "1.3 GiB");
    }

    #[test]
    fn peers_are_a_table_across_backends_this_machine_first_then_online() {
        let v = json!({"peers": [
            {"name": "zed.t.ts.net", "backend": "leoank", "online": false, "self": false, "path": {"kind": "none"}, "rx_bytes": 0, "tx_bytes": 0, "address": null},
            {"name": "ghost.t.ts.net", "backend": "leoank", "online": true, "self": false, "path": {"kind": "direct", "via": "1.2.3.4:41641"}, "rx_bytes": 620, "tx_bytes": 4300, "address": "198.19.36.186"},
            {"name": "me.t.ts.net", "backend": "leoank", "online": true, "self": true, "path": {"kind": "none"}, "rx_bytes": 0, "tx_bytes": 0, "address": null},
            {"name": "far.u.ts.net", "backend": "runxi", "online": true, "self": false, "path": {"kind": "relay", "via": "derp iad"}, "rx_bytes": 0, "tx_bytes": 0, "address": null}
        ], "unavailable": [{"backend": "work", "why": "work is joining"}]});
        let out = peers(&v);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[0], "PEER   BACKEND  STATUS   PATH                  RX     TX       ADDRESS");
        assert_eq!(lines[1], "me     leoank   self     -                     0 B    0 B      -");
        assert_eq!(lines[2], "ghost  leoank   online   direct 1.2.3.4:41641  620 B  4.2 KiB  198.19.36.186");
        assert_eq!(lines[3], "zed    leoank   offline  -                     0 B    0 B      -");
        assert_eq!(lines[4], "far    runxi    online   relay derp iad        0 B    0 B      -");
        assert_eq!(lines[5], "work: work is joining");
    }

    #[test]
    fn a_ping_says_the_way_each_probe_went_and_how_it_ended() {
        let derp = json!({"seq": 1, "peer": "ghost.t.ts.net", "latency_ms": 93.2, "path": {"kind": "relay", "via": "derp iad"}, "error": null});
        assert_eq!(ping_line(&derp), "pong from ghost via derp iad in 93.2 ms");
        let direct = json!({"seq": 2, "peer": "ghost.t.ts.net", "latency_ms": 82.0, "path": {"kind": "direct", "via": "1.2.3.4:41641"}, "error": null});
        assert_eq!(ping_line(&direct), "pong from ghost via direct 1.2.3.4:41641 in 82.0 ms");
        let none = json!({"seq": 1, "peer": "zed.t.ts.net", "latency_ms": null, "path": {"kind": "none"}, "error": "no answer in 5s"});
        assert_eq!(ping_line(&none), "no answer from zed: no answer in 5s");
        assert_eq!(ping_line(&json!({"done": true, "peer": "ghost.t.ts.net", "answered": 2, "direct": true})), "ghost: direct");
        assert_eq!(ping_line(&json!({"done": true, "peer": "ghost.t.ts.net", "answered": 10, "direct": false})), "ghost: 10 answered, not direct yet");
        assert_eq!(ping_line(&json!({"done": true, "peer": "zed.t.ts.net", "answered": 0, "direct": false})), "zed: no answer");
    }

    #[test]
    fn front_ends_show_their_state_detail_and_counters() {
        let v = json!([
            {"name": "dns", "state": "running", "detail": "127.0.0.1:53053", "counters": {"noerror": 12, "queries": 14, "refused": 2}},
            {"name": "tun", "state": "failed", "why": "no device", "detail": "", "counters": {}},
            {"name": "forwards", "state": "running", "detail": "inbound", "counters": {"bytes_in": 4300, "tcp_callers": 1}}
        ]);
        assert_eq!(
            frontends(&v),
            "dns running 127.0.0.1:53053\n  noerror 12, queries 14, refused 2\ntun failed: no device\nforwards running inbound\n  bytes_in 4.2 KiB, tcp_callers 1\n"
        );
    }

    #[test]
    fn status_is_a_line_per_backend_and_per_front_end() {
        let v = json!({
            "backends": [{"name": "leoank", "kind": "tailnet", "state": "ready", "addresses": ["100.91.65.59"], "peers": {"total": 21, "online": 18}, "problems": []},
                         {"name": "work", "kind": "tailnet", "state": "failed", "why": "the key was refused"}],
            "frontends": [{"name": "dns", "state": "running", "detail": "127.0.0.1:53053", "counters": {}}]
        });
        assert_eq!(
            status(&v),
            "BACKEND  KIND     STATE                                    PROBLEMS\nleoank   tailnet  ready 100.91.65.59 21 peers (18 online)  0\nwork     tailnet  failed: the key was refused              0\n\nFRONTEND  STATE    DETAIL\ndns       running  127.0.0.1:53053\n"
        );
    }
}
