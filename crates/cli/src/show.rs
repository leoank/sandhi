//! How the CLI prints the daemon's JSON for a person (ADR-0013); `--json` prints it as it
//! came instead. Each function takes what one request answered and gives the text.
//!
//! One look for every command: tables with a header, columns two spaces apart and numbers
//! right-aligned; detail blocks with a heading line and aligned labels; nothing printed for
//! what is not there (no `-`, no `0 B`); problems as warnings after the table, wrapped to the
//! terminal. Colour only on a terminal (`Paint`): state green, yellow or red, secondary text
//! dim, headers and names bold.

use serde_json::Value;

/// Whether to colour, and how wide the terminal is.
#[derive(Clone, Copy, Debug)]
pub struct Paint {
    pub color: bool,
    pub width: usize,
}

impl Paint {
    /// Plain text, 100 columns: for the tests.
    #[cfg(test)]
    pub const PLAIN: Paint = Paint { color: false, width: 100 };

    /// For standard output: colour on a terminal unless `NO_COLOR` is set or `TERM` is
    /// `dumb`, at the terminal's width.
    pub fn stdout() -> Paint {
        use std::io::IsTerminal;
        let tty = std::io::stdout().is_terminal();
        let color = tty && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty()) && std::env::var("TERM").map_or(true, |t| t != "dumb");
        Paint { color, width: if tty { terminal_width().unwrap_or(100) } else { 100 } }
    }

    fn paint(&self, text: &str, tone: Tone) -> String {
        let code = match tone {
            Tone::Plain => return text.to_string(),
            Tone::Bold => "1",
            Tone::Dim => "2",
            Tone::Good => "32",
            Tone::Warn => "33",
            Tone::Bad => "31",
        };
        if self.color && !text.is_empty() { format!("\x1b[{code}m{text}\x1b[0m") } else { text.to_string() }
    }
}

fn terminal_width() -> Option<usize> {
    // SAFETY: TIOCGWINSZ fills a winsize; the descriptor is standard output.
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    let ok = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) } == 0;
    (ok && ws.ws_col >= 40).then_some(ws.ws_col as usize)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    Plain,
    Bold,
    Dim,
    Good,
    Warn,
    Bad,
}

/// A table cell: its text, its tone, and whether it sits right (numbers).
struct Cell {
    text: String,
    tone: Tone,
    right: bool,
}

fn cell(text: impl Into<String>, tone: Tone) -> Cell {
    Cell { text: text.into(), tone, right: false }
}

fn num(text: impl Into<String>, tone: Tone) -> Cell {
    Cell { text: text.into(), tone, right: true }
}

/// Rows under a bold header, each column as wide as its widest cell, two spaces apart; a
/// `None` row is a blank line between groups. Widths are taken on the text, before colour.
fn table(p: Paint, header: &[(&str, bool)], rows: &[Option<Vec<Cell>>]) -> String {
    let cols = header.len();
    let mut widths: Vec<usize> = header.iter().map(|(h, _)| h.chars().count()).collect();
    for r in rows.iter().flatten() {
        for (c, x) in r.iter().enumerate().take(cols) {
            widths[c] = widths[c].max(x.text.chars().count());
        }
    }
    let line = |cells: Vec<(String, Tone, bool)>| {
        let mut out = String::new();
        let last = cells.iter().rposition(|(t, _, _)| !t.is_empty()).map_or(0, |i| i + 1);
        for (c, (text, tone, right)) in cells.into_iter().enumerate().take(last) {
            if c > 0 {
                out += "  ";
            }
            let pad = " ".repeat(widths[c] - text.chars().count());
            let painted = p.paint(&text, tone);
            // the last cell carries no padding after it
            if right {
                out += &(pad + &painted);
            } else if c + 1 == last {
                out += &painted;
            } else {
                out += &(painted + &pad);
            }
        }
        out + "\n"
    };
    let mut out = line(header.iter().map(|(h, right)| (h.to_string(), Tone::Bold, *right)).collect());
    for r in rows {
        match r {
            Some(r) => out += &line(r.iter().map(|x| (x.text.clone(), x.tone, x.right)).collect()),
            None => out.push('\n'),
        }
    }
    out
}

/// `text` broken into lines of at most `width` characters at spaces (a longer word keeps
/// its own line).
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let cur = lines.last_mut().unwrap();
        if !cur.is_empty() && cur.chars().count() + 1 + word.chars().count() > width {
            lines.push(word.to_string());
        } else {
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(word);
        }
    }
    lines
}

/// A block's labelled lines, labels padded to the longest. A value may hold several lines
/// (`\n`), and each is wrapped to the terminal; all keep the value's indent.
fn fields(p: Paint, lines: &[(&str, String, Tone)]) -> String {
    let w = lines.iter().map(|(l, _, _)| l.chars().count()).max().unwrap_or(0);
    let room = p.width.saturating_sub(w + 4).max(20);
    let mut out = String::new();
    for (label, value, tone) in lines {
        let mut first = true;
        for part in value.split('\n') {
            // forwards' columns are their own: wrap only prose
            let pieces = if part.chars().count() > room && !part.contains("  ") { wrap(part, room) } else { vec![part.to_string()] };
            for piece in pieces {
                let lead = if first { format!("{}{}", p.paint(label, Tone::Dim), " ".repeat(w - label.chars().count())) } else { " ".repeat(w) };
                out += &format!("  {lead}  {}\n", p.paint(&piece, *tone));
                first = false;
            }
        }
    }
    out
}

/// `prefix text`, wrapped at the terminal's width with the text's indent kept.
fn notice(p: Paint, tone: Tone, prefix: &str, text: &str) -> String {
    let indent = prefix.chars().count() + 1;
    let lines = wrap(text, p.width.saturating_sub(indent).max(20));
    let mut out = format!("{} {}\n", p.paint(prefix, tone), lines[0]);
    for l in &lines[1..] {
        out += &format!("{}{l}\n", " ".repeat(indent));
    }
    out
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn strs(v: &Value) -> Vec<&str> {
    list(v).iter().map(s).collect()
}

fn n(v: &Value) -> u64 {
    v.as_u64().unwrap_or(0)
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

/// Traffic for a table: nothing when there was none.
fn traffic(n: u64) -> String {
    if n == 0 { String::new() } else { bytes(n) }
}

/// The first label of a machine's name: `ghost001` for `ghost001.tail1234.ts.net`.
fn short(name: &str) -> &str {
    name.split('.').next().unwrap_or_default()
}

/// `$HOME/...` as `~/...`.
fn home(path: &str) -> String {
    match std::env::var("HOME") {
        Ok(h) if !h.is_empty() && path.starts_with(&format!("{h}/")) => format!("~{}", &path[h.len()..]),
        _ => path.to_string(),
    }
}

/// An iroh endpoint id: 64 hex characters.
fn is_endpoint_id(x: &str) -> bool {
    x.len() == 64 && x.bytes().all(|b| b.is_ascii_hexdigit())
}

/// What a backend says it is on its network: a tailnet's addresses, or an iroh endpoint's
/// id and relay (the daemon sends `<id> via <relay>`).
struct Identity {
    addresses: Vec<String>,
    id: Option<String>,
    relay: Option<String>,
}

fn identity(b: &Value) -> Identity {
    let all = strs(&b["addresses"]);
    if let [one] = all.as_slice()
        && let Some((id, relay)) = one.split_once(" via ")
        && is_endpoint_id(id)
    {
        return Identity { addresses: vec![], id: Some(id.into()), relay: Some(relay.into()) };
    }
    Identity { addresses: all.into_iter().map(String::from).collect(), id: None, relay: None }
}

/// A relay URL as its host: `sandhi-iroh.leoank.me` for `https://sandhi-iroh.leoank.me/`.
fn relay_host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split(['/', ':']).next().unwrap_or(rest)
}

fn state_tone(state: &str) -> Tone {
    match state {
        "ready" | "running" | "online" => Tone::Good,
        "failed" => Tone::Bad,
        "off" | "offline" => Tone::Dim,
        _ => Tone::Warn,
    }
}

/// A path as a person reads it: `direct 1.2.3.4:41641`, `relay derp nyc`, `relay
/// sandhi-iroh.leoank.me`; empty when there is none yet.
fn path(p: &Value) -> (String, Tone) {
    match s(&p["kind"]) {
        "direct" => (format!("direct {}", s(&p["via"])), Tone::Good),
        "relay" => (format!("relay {}", relay_host(s(&p["via"]))), Tone::Warn),
        _ => (String::new(), Tone::Plain),
    }
}

/// Forwards as lines, consecutive ports with the same protocol and target host and offset
/// as one range: `udp  60001-60010  → 127.0.0.1:60001-60010`.
fn forwards(fs: &[Value]) -> Vec<String> {
    struct Run {
        proto: String,
        host: String,
        from: u64,
        to: u64,
        target: u64,
    }
    let mut runs: Vec<Run> = Vec::new();
    for f in fs {
        let proto = if s(&f["protocol"]) == "udp" { "udp" } else { "tcp" };
        let port = n(&f["port"]);
        let to = s(&f["to"]);
        let (host, tport) = match to.rsplit_once(':').map(|(h, p)| (h, p.parse::<u64>())) {
            Some((h, Ok(tp))) => (h.to_string(), tp),
            _ => (to.to_string(), u64::MAX),
        };
        if let Some(r) = runs.last_mut()
            && r.proto == proto
            && r.host == host
            && port == r.to + 1
            && tport != u64::MAX
            && tport == r.target + (port - r.from)
        {
            r.to = port;
            continue;
        }
        runs.push(Run { proto: proto.into(), host, from: port, to: port, target: tport });
    }
    let ports = |r: &Run| if r.from == r.to { r.from.to_string() } else { format!("{}-{}", r.from, r.to) };
    let target = |r: &Run| match r.target {
        u64::MAX => r.host.clone(),
        t if r.from == r.to => format!("{}:{t}", r.host),
        t => format!("{}:{t}-{}", r.host, t + (r.to - r.from)),
    };
    let w = runs.iter().map(|r| ports(r).len()).max().unwrap_or(0);
    runs.iter().map(|r| format!("{}  {:<w$}  → {}", r.proto, ports(r), target(r))).collect()
}

/// `sandhi status`: a line per backend and per front end, then what needs attention.
pub fn status(v: &Value, p: Paint) -> String {
    let mut warnings = Vec::new();
    let mut rows = Vec::new();
    for b in list(&v["backends"]) {
        let name = s(&b["name"]);
        let state = s(&b["state"]);
        let id = identity(b);
        let on = if state == "ready" {
            let address = match (&id.id, &id.relay) {
                (Some(i), Some(r)) => format!("{} via {}", &i[..10], relay_host(r)),
                _ => id.addresses.iter().find(|a| !a.contains(':')).or(id.addresses.first()).cloned().unwrap_or_default(),
            };
            let peers = match (b["peers"]["online"].as_u64(), b["peers"]["total"].as_u64()) {
                (Some(o), Some(t)) => format!("{o}/{t}"),
                _ => String::new(),
            };
            (peers, address)
        } else {
            (String::new(), String::new())
        };
        if state == "failed" {
            warnings.push((Tone::Bad, "error:", format!("{name}: {}", s(&b["why"]))));
        }
        for problem in strs(&b["problems"]) {
            warnings.push((Tone::Warn, "warning:", format!("{name}: {problem}")));
        }
        rows.push(Some(vec![cell(name, Tone::Bold), cell(s(&b["kind"]), Tone::Dim), cell(state, state_tone(state)), num(on.0, Tone::Plain), cell(on.1, Tone::Plain)]));
    }
    let mut out = table(p, &[("BACKEND", false), ("KIND", false), ("STATE", false), ("ONLINE", true), ("IDENTITY", false)], &rows);
    out.push('\n');
    // the router, between the backends and the front ends (ADR-0016)
    if let Some(mode) = v["router"]["mode"].as_str() {
        let (word, tone) = if mode == "enforce" { ("enforcing", Tone::Good) } else { ("auditing", Tone::Warn) };
        let row = vec![cell("router", Tone::Bold), cell(word, tone), cell(counters(&v["router"]["counters"]), Tone::Plain)];
        out += &table(p, &[("ROUTER", false), ("MODE", false), ("DECISIONS", false)], &[Some(row)]);
        out.push('\n');
    }
    let mut rows = Vec::new();
    for f in list(&v["frontends"]) {
        let state = s(&f["state"]);
        if state == "failed" {
            warnings.push((Tone::Bad, "error:", format!("{}: {}", s(&f["name"]), s(&f["why"]))));
        }
        rows.push(Some(vec![cell(s(&f["name"]), Tone::Bold), cell(state, state_tone(state)), cell(home(s(&f["detail"])), Tone::Plain)]));
    }
    out += &table(p, &[("FRONT END", false), ("STATE", false), ("DETAIL", false)], &rows);
    if !warnings.is_empty() {
        out.push('\n');
        for (tone, prefix, text) in warnings {
            out += &notice(p, tone, prefix, &text);
        }
    }
    out
}

/// `sandhi backends`: each backend in full, a blank line between them.
pub fn backends(v: &Value, p: Paint) -> String {
    let mut blocks = Vec::new();
    for b in list(v) {
        let state = s(&b["state"]);
        let mut head = format!("{}  {}  {}", p.paint(s(&b["name"]), Tone::Bold), p.paint(s(&b["kind"]), Tone::Dim), p.paint(state, state_tone(state)));
        if let (Some(o), Some(t)) = (b["peers"]["online"].as_u64(), b["peers"]["total"].as_u64()) {
            head += &format!("  {}", p.paint(&format!("{o} of {t} peers online"), Tone::Dim));
        }
        let mut lines: Vec<(&str, String, Tone)> = Vec::new();
        if state == "failed" {
            lines.push(("error", s(&b["why"]).to_string(), Tone::Bad));
        }
        let id = identity(b);
        if let Some(i) = id.id {
            lines.push(("identity", i, Tone::Plain));
        }
        if let Some(r) = id.relay {
            lines.push(("relay", r, Tone::Plain));
        }
        if !id.addresses.is_empty() {
            lines.push(("addresses", id.addresses.join(", "), Tone::Plain));
        }
        let domains = strs(&b["domains"]);
        if !domains.is_empty() {
            lines.push(("domains", domains.join(", "), Tone::Plain));
        }
        if !s(&b["zone"]).is_empty() {
            lines.push(("names", format!("<peer>.{}", s(&b["zone"])), Tone::Plain));
        }
        let fw = forwards(list(&b["forwards"]));
        if !fw.is_empty() {
            lines.push(("forwards", fw.join("\n"), Tone::Plain));
        }
        for problem in strs(&b["problems"]) {
            lines.push(("warning", problem.to_string(), Tone::Warn));
        }
        blocks.push(format!("{head}\n{}", fields(p, &lines)));
    }
    blocks.join("\n")
}

/// `sandhi peers`: a row per machine, grouped by backend (this machine first, then online,
/// then offline), then a count.
pub fn peers(v: &Value, p: Paint) -> String {
    let mut ps: Vec<&Value> = list(&v["peers"]).iter().collect();
    ps.sort_by_key(|x| (s(&x["backend"]).to_string(), x["self"] != true, x["online"] != true, s(&x["name"]).to_string()));
    let mut rows = Vec::new();
    let (mut online, mut backends) = (0, 0);
    let mut last = None;
    for x in &ps {
        let backend = s(&x["backend"]);
        if last != Some(backend) {
            if last.is_some() {
                rows.push(None);
            }
            last = Some(backend);
            backends += 1;
        }
        let (status, tone) = if x["self"] == true {
            ("this machine", Tone::Dim)
        } else if x["online"] == true {
            online += 1;
            ("online", Tone::Good)
        } else {
            ("offline", Tone::Dim)
        };
        let row_tone = if status == "offline" { Tone::Dim } else { Tone::Plain };
        let (path, path_tone) = path(&x["path"]);
        rows.push(Some(vec![
            cell(short(s(&x["name"])), if row_tone == Tone::Dim { Tone::Dim } else { Tone::Bold }),
            cell(backend, Tone::Dim),
            cell(status, tone),
            cell(path, path_tone),
            num(traffic(n(&x["rx_bytes"])), row_tone),
            num(traffic(n(&x["tx_bytes"])), row_tone),
            cell(x["address"].as_str().unwrap_or_default(), row_tone),
        ]));
    }
    let mut out = table(p, &[("PEER", false), ("BACKEND", false), ("STATUS", false), ("PATH", false), ("IN", true), ("OUT", true), ("TUN ADDRESS", false)], &rows);
    let others = ps.iter().filter(|x| x["self"] != true).count();
    let plural = |k: usize, one: &str, many: &str| if k == 1 { format!("{k} {one}") } else { format!("{k} {many}") };
    out += &format!("\n{}\n", p.paint(&format!("{} online of {} on {}", online, plural(others, "peer", "peers"), plural(backends, "backend", "backends")), Tone::Dim));
    let unavailable = list(&v["unavailable"]);
    if !unavailable.is_empty() {
        out.push('\n');
        for u in unavailable {
            out += &notice(p, Tone::Warn, "warning:", &format!("{}: {}", s(&u["backend"]), s(&u["why"])));
        }
    }
    out
}

/// `sandhi peer <name>`: each machine the name means, in full, a blank line between them.
pub fn peer(v: &Value, p: Paint) -> String {
    let mut blocks = Vec::new();
    for x in list(&v["peers"]) {
        let (status, tone) = if x["self"] == true {
            ("this machine", Tone::Dim)
        } else if x["online"] == true {
            ("online", Tone::Good)
        } else {
            ("offline", Tone::Dim)
        };
        let name = s(&x["name"]);
        let backend = s(&x["backend"]);
        let head = format!("{}  {}  {}", p.paint(name, Tone::Bold), p.paint(backend, Tone::Dim), p.paint(status, tone));
        let addresses = strs(&x["addresses"]);
        let iroh = matches!(addresses.as_slice(), [a] if is_endpoint_id(a));
        let mut lines: Vec<(&str, String, Tone)> = vec![("names", strs(&x["names"]).join(", "), Tone::Plain)];
        if iroh {
            lines.push(("identity", addresses[0].to_string(), Tone::Plain));
        } else if !addresses.is_empty() {
            lines.push(("addresses", addresses.join(", "), Tone::Plain));
        }
        if let Some(a) = x["address"].as_str() {
            lines.push(("tun address", a.to_string(), Tone::Plain));
        }
        if !s(&x["os"]).is_empty() {
            lines.push(("os", s(&x["os"]).to_string(), Tone::Plain));
        }
        if x["self"] != true {
            let (pth, pt) = path(&x["path"]);
            let reach = if iroh { format!("{}.{backend}", short(name)) } else { name.to_string() };
            lines.push(if pth.is_empty() { ("path", format!("none yet; `sandhi ping {reach}` opens one"), Tone::Dim) } else { ("path", pth, pt) });
            lines.push(("traffic", format!("{} in, {} out", bytes(n(&x["rx_bytes"])), bytes(n(&x["tx_bytes"]))), Tone::Plain));
            // iroh has no handshake to report
            if !iroh {
                lines.push(("handshake", x["last_handshake"].as_str().unwrap_or("never").to_string(), Tone::Plain));
            }
        }
        blocks.push(format!("{head}\n{}", fields(p, &lines)));
    }
    blocks.join("\n")
}

/// What `sandhi ping` has seen so far, for the closing line.
#[derive(Default)]
pub struct PingTally {
    sent: u32,
    rtts: Vec<f64>,
    direct_at: Option<u32>,
}

/// `sandhi ping`'s first line.
pub fn ping_head(name: &str, p: Paint) -> String {
    format!("{} {}", p.paint("PING", Tone::Bold), p.paint(name, Tone::Bold))
}

/// One `sandhi ping` line, a probe or the closing one, and what it adds to the tally.
pub fn ping_line(v: &Value, t: &mut PingTally, p: Paint) -> String {
    if v["done"] == true {
        return ping_end(v, t, p);
    }
    t.sent += 1;
    let seq = v["seq"].as_u64().unwrap_or(t.sent as u64);
    let seq = p.paint(&format!("{seq:>3}"), Tone::Dim);
    match (v["latency_ms"].as_f64(), v["error"].as_str()) {
        (Some(ms), _) => {
            t.rtts.push(ms);
            let (pth, tone) = path(&v["path"]);
            if v["path"]["kind"] == "direct" && t.direct_at.is_none() {
                t.direct_at = Some(t.sent);
            }
            format!("{seq}  {:>8}  {}", format!("{ms:.1} ms"), p.paint(&pth, tone))
        }
        (None, e) => format!("{seq}  {:>8}  {}", p.paint("timeout", Tone::Bad), p.paint(e.unwrap_or("no answer"), Tone::Dim)),
    }
}

fn ping_end(v: &Value, t: &PingTally, p: Paint) -> String {
    let peer = short(s(&v["peer"]));
    let answered = t.rtts.len();
    let mut out = format!("\n{peer}: {} sent, {answered} answered", t.sent);
    if answered > 0 {
        let min = t.rtts.iter().cloned().fold(f64::INFINITY, f64::min);
        let max = t.rtts.iter().cloned().fold(0.0, f64::max);
        let avg = t.rtts.iter().sum::<f64>() / answered as f64;
        out += &format!(", round trip min/avg/max {min:.1}/{avg:.1}/{max:.1} ms");
    }
    out.push('\n');
    let verdict = match (answered, v["direct"] == true, t.direct_at) {
        (0, _, _) => p.paint("no answer", Tone::Bad),
        (_, true, Some(1)) => p.paint("direct", Tone::Good),
        (_, true, Some(k)) => p.paint(&format!("direct from probe {k}"), Tone::Good),
        (_, true, None) => p.paint("direct", Tone::Good),
        (_, false, _) => p.paint("not direct yet: every answer came through a relay", Tone::Warn),
    };
    out + &verdict
}

/// A front end's counters as a person reads them: totals first, each with what of it is
/// open now (`6 TCP flows (0 open)`), then outcomes, then bytes in and out; a counter this
/// does not know comes after, by its own name.
fn counters(c: &Value) -> String {
    // (counter, one, many, the gauge of those open now)
    const KNOWN: &[(&str, &str, &str, Option<&str>)] = &[
        ("requests", "request", "requests", None),
        ("queries", "query", "queries", None),
        ("connects", "connect", "connects", Some("connects_open")),
        ("tcp_flows", "TCP flow", "TCP flows", Some("tcp_open")),
        ("tcp_callers", "TCP caller", "TCP callers", Some("tcp_open")),
        ("udp_flows", "UDP flow", "UDP flows", Some("udp_open")),
        ("udp_callers", "UDP caller", "UDP callers", Some("udp_open")),
        ("listening", "listening", "listening", None),
        ("noerror", "answered", "answered", None),
        ("answered", "answered", "answered", None),
        ("nxdomain", "not found", "not found", None),
        ("servfail", "failed", "failed", None),
        ("other", "other answer", "other answers", None),
        ("pings_answered", "ping answered", "pings answered", None),
        ("refused", "refused", "refused", None),
        ("connects_refused", "connect refused", "connects refused", None),
        ("tcp_refused", "TCP refused", "TCP refused", None),
        ("udp_refused", "UDP refused", "UDP refused", None),
        ("refused_locally", "refused here", "refused here", None),
        ("in_allowed", "let in", "let in", None),
        ("in_refused", "refused in", "refused in", None),
        ("in_audited", "let in by the audit", "let in by the audit", None),
        ("out_allowed", "let out", "let out", None),
        ("out_refused", "refused out", "refused out", None),
        ("out_audited", "let out by the audit", "let out by the audit", None),
        ("across_allowed", "bridged", "bridged", None),
        ("across_refused", "refused across", "refused across", None),
        ("across_audited", "bridged by the audit", "bridged by the audit", None),
        ("dropped", "dropped", "dropped", None),
        ("fragments_dropped", "fragment dropped", "fragments dropped", None),
    ];
    let Some(map) = c.as_object() else { return String::new() };
    let mut used: Vec<&str> = vec!["bytes_in", "bytes_out"];
    let mut parts = Vec::new();
    for (key, one, many, open) in KNOWN {
        let Some(v) = map.get(*key) else { continue };
        used.push(key);
        let mut part = format!("{} {}", n(v), if n(v) == 1 { one } else { many });
        if let Some(o) = open
            && let Some(ov) = map.get(*o)
        {
            used.push(o);
            part += &format!(" ({} open)", n(ov));
        }
        parts.push(part);
    }
    for (k, v) in map {
        if !used.contains(&k.as_str()) {
            parts.push(format!("{} {}", n(v), k.replace('_', " ")));
        }
    }
    for (k, word) in [("bytes_in", "in"), ("bytes_out", "out")] {
        if let Some(v) = map.get(k) {
            parts.push(format!("{} {word}", bytes(n(v))));
        }
    }
    parts.join(" · ")
}

/// `sandhi frontends`: each front end, its state and detail, and its counters beneath.
pub fn frontends(v: &Value, p: Paint) -> String {
    let fs = list(v);
    let nw = fs.iter().map(|f| s(&f["name"]).chars().count()).max().unwrap_or(0);
    let sw = fs.iter().map(|f| s(&f["state"]).chars().count()).max().unwrap_or(0);
    let mut out = String::new();
    for f in fs {
        let (name, state) = (s(&f["name"]), s(&f["state"]));
        let detail = if state == "failed" { p.paint(s(&f["why"]), Tone::Bad) } else { home(s(&f["detail"])) };
        let pad = |x: &str, w: usize| " ".repeat(w - x.chars().count());
        out += format!("{}{}  {}{}  {detail}", p.paint(name, Tone::Bold), pad(name, nw), p.paint(state, state_tone(state)), pad(state, sw)).trim_end();
        out.push('\n');
        let c = counters(&f["counters"]);
        if !c.is_empty() {
            out += &format!("{}  {}\n", " ".repeat(nw), p.paint(&c, Tone::Dim));
        }
    }
    out
}

/// `sandhi router` (ADR-0016): its mode, what its rules hold, the local refusals and the
/// decisions made; or what a change answered.
pub fn router(v: &Value, p: Paint) -> String {
    if let Some(id) = v["id"].as_str() {
        return format!("refused here from now on: {}\n", p.paint(id, Tone::Bold));
    }
    if v["ok"] == true {
        return "taken back\n".into();
    }
    if let Some(n) = v["version"].as_u64() {
        return format!("the hub's bundle {n} is in force\n");
    }
    let mode = s(&v["mode"]);
    let (word, tone) = if mode == "enforce" { ("enforcing", Tone::Good) } else { ("auditing", Tone::Warn) };
    let mut out = format!("{}  {}\n", p.paint("router", Tone::Bold), p.paint(word, tone));
    let count = |n: &Value, one: &str, many: &str| {
        let n = n.as_u64().unwrap_or(0);
        (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { many }))
    };
    let held: Vec<String> = [
        count(&v["machines"], "machine", "machines"),
        count(&v["allow"], "allow entry", "allow entries"),
        count(&v["policy_files"], "policy file", "policy files"),
    ]
    .into_iter()
    .flatten()
    .collect();
    let mut lines = vec![("rules", if held.is_empty() { "none: every flow is refused".into() } else { held.join(" · ") }, Tone::Plain)];
    if v["hub"].is_object() {
        let from = match v["hub"]["bundle"].as_u64() {
            Some(n) => format!("the hub's bundle {n}"),
            None => "the config file, until the hub's first bundle".into(),
        };
        lines.push(("from", from, Tone::Plain));
    }
    for (i, e) in list(&v["local"]["deny"]).iter().enumerate() {
        lines.push((if i == 0 { "refused here" } else { "" }, format!("deny#{}  {}", i + 1, entry(e)), Tone::Plain));
    }
    let c = counters(&v["counters"]);
    if !c.is_empty() {
        lines.push(("decisions", c, Tone::Dim));
    }
    out += &fields(p, &lines);
    out
}

/// A rule's entry as one line: `in on leoank from machine:karkinos ports 22 tcp`.
fn entry(e: &Value) -> String {
    let mut parts = vec![s(&e["direction"]).to_string()];
    if let Some(b) = e["backend"].as_str() {
        parts.push(format!("on {b}"));
    }
    if let Some(b) = e["to_backend"].as_str() {
        parts.push(format!("to {b}"));
    }
    for (key, word) in [("from", "from"), ("to", "to")] {
        let w = strs(&e[key]);
        if !w.is_empty() {
            parts.push(format!("{word} {}", w.join(", ")));
        }
    }
    let ports = strs(&e["ports"]);
    if !ports.is_empty() {
        parts.push(format!("ports {}", ports.join(", ")));
    }
    if let Some(pr) = e["protocol"].as_str() {
        parts.push(pr.to_string());
    }
    parts.retain(|x| !x.is_empty());
    if parts.is_empty() { "everything".into() } else { parts.join(" ") }
}

/// `sandhi why`: the verdict and the rule behind it.
pub fn why(v: &Value, p: Paint) -> String {
    let by = strs(&v["by"]).join(", ");
    let by = if by == "default" { "no rule allows it".to_string() } else { format!("by {by}") };
    let whose = if v["candidate"] == true { " (the candidate's rules)" } else { "" };
    let line = if v["allowed"] == true {
        p.paint(&format!("allowed {by}{whose}"), Tone::Good)
    } else if v["enforced"] == true {
        p.paint(&format!("refused: {by}{whose}"), Tone::Bad)
    } else {
        p.paint(&format!("refused: {by}{whose}; it goes ahead while the router audits"), Tone::Warn)
    };
    format!("{line}\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_router_reads_as_its_mode_rules_refusals_and_decisions() {
        let v = json!({
            "mode": "enforce", "machines": 3, "allow": 1, "policy_files": 0, "deny": 1,
            "local": {"deny": [{"direction": "in", "from": ["machine:karkinos"], "ports": ["22"], "protocol": "tcp"}]},
            "counters": {"in_allowed": 2, "in_refused": 1}
        });
        assert_eq!(
            router(&v, P),
            "\
router  enforcing
  rules         3 machines · 1 allow entry
  refused here  deny#1  in from machine:karkinos ports 22 tcp
  decisions     2 let in · 1 refused in
"
        );
        assert_eq!(router(&json!({"mode": "audit", "counters": {}}), P), "router  auditing\n  rules  none: every flow is refused\n");
        assert_eq!(router(&json!({"id": "deny#2"}), P), "refused here from now on: deny#2\n");
    }

    #[test]
    fn why_names_the_rule_and_says_what_the_audit_does() {
        assert_eq!(why(&json!({"allowed": true, "enforced": true, "by": ["allow#1"]}), P), "allowed by allow#1\n");
        assert_eq!(why(&json!({"allowed": false, "enforced": true, "by": ["default"]}), P), "refused: no rule allows it\n");
        assert_eq!(
            why(&json!({"allowed": false, "enforced": false, "by": ["deny#1"], "candidate": true}), P),
            "refused: by deny#1 (the candidate's rules); it goes ahead while the router audits\n"
        );
    }

    const P: Paint = Paint::PLAIN;

    #[test]
    fn bytes_read_as_a_person_reads_them() {
        assert_eq!(bytes(812), "812 B");
        assert_eq!(bytes(4300), "4.2 KiB");
        assert_eq!(bytes(1_395_864_371), "1.3 GiB");
    }

    #[test]
    fn peers_are_grouped_by_backend_this_machine_first_with_nothing_for_what_is_not_there() {
        let v = json!({"peers": [
            {"name": "zed.t.ts.net", "backend": "leoank", "online": false, "self": false, "path": {"kind": "none"}, "rx_bytes": 0, "tx_bytes": 0, "address": null},
            {"name": "ghost.t.ts.net", "backend": "leoank", "online": true, "self": false, "path": {"kind": "direct", "via": "1.2.3.4:41641"}, "rx_bytes": 620, "tx_bytes": 4300, "address": "198.19.36.186"},
            {"name": "me.t.ts.net", "backend": "leoank", "online": true, "self": true, "path": {"kind": "none"}, "rx_bytes": 0, "tx_bytes": 0, "address": null},
            {"name": "far", "backend": "mesh", "online": true, "self": false, "path": {"kind": "relay", "via": "https://relay.example.com/"}, "rx_bytes": 0, "tx_bytes": 0, "address": null}
        ], "unavailable": [{"backend": "work", "why": "work is joining"}]});
        assert_eq!(
            peers(&v, P),
            "\
PEER   BACKEND  STATUS        PATH                        IN      OUT  TUN ADDRESS
me     leoank   this machine
ghost  leoank   online        direct 1.2.3.4:41641     620 B  4.2 KiB  198.19.36.186
zed    leoank   offline

far    mesh     online        relay relay.example.com

2 online of 3 peers on 2 backends

warning: work: work is joining
"
        );
    }

    #[test]
    fn a_ping_says_the_way_each_probe_went_and_sums_up_with_round_trips() {
        let mut t = PingTally::default();
        let derp = json!({"seq": 1, "peer": "ghost.t.ts.net", "latency_ms": 93.2, "path": {"kind": "relay", "via": "derp iad"}, "error": null});
        assert_eq!(ping_line(&derp, &mut t, P), "  1   93.2 ms  relay derp iad");
        let direct = json!({"seq": 2, "peer": "ghost.t.ts.net", "latency_ms": 82.0, "path": {"kind": "direct", "via": "1.2.3.4:41641"}, "error": null});
        assert_eq!(ping_line(&direct, &mut t, P), "  2   82.0 ms  direct 1.2.3.4:41641");
        let end = json!({"done": true, "peer": "ghost.t.ts.net", "answered": 2, "direct": true});
        assert_eq!(ping_line(&end, &mut t, P), "\nghost: 2 sent, 2 answered, round trip min/avg/max 82.0/87.6/93.2 ms\ndirect from probe 2");

        let mut t = PingTally::default();
        let none = json!({"seq": 1, "peer": "zed.t.ts.net", "latency_ms": null, "path": {"kind": "none"}, "error": "no answer in 5s"});
        assert_eq!(ping_line(&none, &mut t, P), "  1   timeout  no answer in 5s");
        assert_eq!(ping_line(&json!({"done": true, "peer": "zed.t.ts.net", "answered": 0, "direct": false}), &mut t, P), "\nzed: 1 sent, 0 answered\nno answer");

        let mut t = PingTally::default();
        let iroh = json!({"seq": 1, "peer": "far", "latency_ms": 101.0, "path": {"kind": "relay", "via": "https://relay.example.com/"}, "error": null});
        assert_eq!(ping_line(&iroh, &mut t, P), "  1  101.0 ms  relay relay.example.com");
        assert_eq!(ping_line(&json!({"done": true, "peer": "far", "answered": 1, "direct": false}), &mut t, P).lines().last(), Some("not direct yet: every answer came through a relay"));
    }

    #[test]
    fn front_ends_show_their_state_detail_and_readable_counters() {
        let v = json!([
            {"name": "dns", "state": "running", "detail": "127.0.0.1:53053", "counters": {"noerror": 12, "nxdomain": 1, "queries": 14}},
            {"name": "tun", "state": "failed", "why": "no device", "detail": "", "counters": {}},
            {"name": "forwards", "state": "running", "detail": "inbound", "counters": {"bytes_in": 4300, "bytes_out": 10, "tcp_callers": 1, "tcp_open": 0}}
        ]);
        assert_eq!(
            frontends(&v, P),
            "\
dns       running  127.0.0.1:53053
          14 queries · 12 answered · 1 not found
tun       failed   no device
forwards  running  inbound
          1 TCP caller (0 open) · 4.2 KiB in · 10 B out
"
        );
    }

    #[test]
    fn status_is_a_line_per_backend_and_front_end_then_what_needs_attention() {
        let v = json!({
            "backends": [{"name": "leoank", "kind": "tailnet", "state": "ready", "addresses": ["100.91.65.59", "fd7a:115c:a1e0::1"], "peers": {"total": 21, "online": 18}, "problems": []},
                         {"name": "mesh", "kind": "iroh", "state": "ready", "addresses": ["0e76836163af7826a7100587213d8acb41a4e45279ff2aa8ddc41a1e672b79e1 via https://relay.example.com/"], "peers": {"total": 2, "online": 0}, "problems": ["the system's client is on mesh too"]},
                         {"name": "work", "kind": "tailnet", "state": "failed", "why": "the key was refused"}],
            "router": {"mode": "audit", "counters": {"in_allowed": 4, "in_audited": 1}},
            "frontends": [{"name": "dns", "state": "running", "detail": "127.0.0.1:53053", "counters": {}}]
        });
        assert_eq!(
            status(&v, P),
            "\
BACKEND  KIND     STATE   ONLINE  IDENTITY
leoank   tailnet  ready    18/21  100.91.65.59
mesh     iroh     ready      0/2  0e76836163 via relay.example.com
work     tailnet  failed

ROUTER  MODE      DECISIONS
router  auditing  4 let in · 1 let in by the audit

FRONT END  STATE    DETAIL
dns        running  127.0.0.1:53053

warning: mesh: the system's client is on mesh too
error: work: the key was refused
"
        );
    }

    #[test]
    fn backends_are_blocks_with_forwards_as_ranges_and_nothing_empty() {
        let mut fw = vec![json!({"port": 22, "protocol": "tcp", "to": "127.0.0.1:22"})];
        fw.extend((60001..=60010).map(|p| json!({"port": p, "protocol": "udp", "to": format!("127.0.0.1:{p}")})));
        let v = json!([
            {"name": "mesh", "kind": "iroh", "state": "ready", "addresses": ["0e76836163af7826a7100587213d8acb41a4e45279ff2aa8ddc41a1e672b79e1 via https://relay.example.com/"], "peers": {"total": 2, "online": 1}, "domains": [], "zone": "mesh.internal", "forwards": fw, "problems": []},
            {"name": "leoank", "kind": "tailnet", "state": "ready", "addresses": ["100.91.65.59"], "peers": {"total": 3, "online": 3}, "domains": ["tail1234.ts.net"], "zone": "leoank.internal", "forwards": [], "problems": ["a problem"]}
        ]);
        assert_eq!(
            backends(&v, P),
            "\
mesh  iroh  ready  1 of 2 peers online
  identity  0e76836163af7826a7100587213d8acb41a4e45279ff2aa8ddc41a1e672b79e1
  relay     https://relay.example.com/
  names     <peer>.mesh.internal
  forwards  tcp  22           → 127.0.0.1:22
            udp  60001-60010  → 127.0.0.1:60001-60010

leoank  tailnet  ready  3 of 3 peers online
  addresses  100.91.65.59
  domains    tail1234.ts.net
  names      <peer>.leoank.internal
  warning    a problem
"
        );
    }

    #[test]
    fn a_peer_on_iroh_shows_its_identity_and_no_handshake() {
        let v = json!({"peers": [{"name": "ghost001", "backend": "mesh", "online": false, "self": false, "names": ["ghost001", "ghost001.mesh.internal"],
            "addresses": ["16b6160bc364a847b0db832d82606fd2fb42facc6d95944d81d441385d56746b"], "address": "198.19.51.73", "os": "", "path": {"kind": "none"}, "rx_bytes": 0, "tx_bytes": 0, "last_handshake": null}]});
        assert_eq!(
            peer(&v, P),
            "\
ghost001  mesh  offline
  names        ghost001, ghost001.mesh.internal
  identity     16b6160bc364a847b0db832d82606fd2fb42facc6d95944d81d441385d56746b
  tun address  198.19.51.73
  path         none yet; `sandhi ping ghost001.mesh` opens one
  traffic      0 B in, 0 B out
"
        );
    }

    #[test]
    fn colour_only_when_asked_and_widths_ignore_it() {
        let v = json!([{"name": "dns", "state": "running", "detail": "x", "counters": {}}]);
        let c = frontends(&v, Paint { color: true, width: 100 });
        assert_eq!(c, "\x1b[1mdns\x1b[0m  \x1b[32mrunning\x1b[0m  x\n");
    }

    #[test]
    fn a_long_value_in_a_block_wraps_under_itself_and_forwards_keep_their_columns() {
        let out = fields(Paint { color: false, width: 40 }, &[("warning", "this machine is also on runxi outside sandhi".into(), Tone::Warn), ("forwards", "tcp  22           → 127.0.0.1:22".into(), Tone::Plain)]);
        assert_eq!(out, "  warning   this machine is also on\n            runxi outside sandhi\n  forwards  tcp  22           → 127.0.0.1:22\n");
    }

    #[test]
    fn a_long_warning_wraps_under_its_text() {
        let out = notice(Paint { color: false, width: 30 }, Tone::Warn, "warning:", "one two three four five six seven eight");
        assert_eq!(out, "warning: one two three four\n         five six seven eight\n");
    }
}
