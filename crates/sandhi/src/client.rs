//! The client side of the control socket: `sandhi connect`, and the requests answered in
//! JSON that the other commands print (ADR-0013).

use std::path::Path;

use anyhow::{Context, Result, bail};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

use crate::daemon::read_line;

async fn dial(socket: &Path) -> Result<UnixStream> {
    UnixStream::connect(socket)
        .await
        .with_context(|| format!("reaching sandhi at {}; is `sandhi up` running?", socket.display()))
}

/// A stream to `host:port` through the daemon, ready for bytes.
pub async fn connect(socket: &Path, host: &str, port: u16) -> Result<UnixStream> {
    if host.is_empty() || host.contains(char::is_whitespace) {
        bail!("{host:?} is not a host name");
    }
    let mut s = dial(socket).await?;
    s.write_all(format!("connect {host} {port}\n").as_bytes()).await?;
    let reply = read_line(&mut s).await?;
    match reply.as_str() {
        "ok" => Ok(s),
        r => bail!("{}", r.strip_prefix("error ").unwrap_or(r)),
    }
}

/// One request answered by one JSON document: `status`, `backends`, `peers [<backend>]`,
/// `peer <name>`, `frontends`. The daemon's `{"error": ...}` is an error here.
pub async fn request(socket: &Path, line: &str) -> Result<serde_json::Value> {
    let mut s = dial(socket).await?;
    s.write_all(format!("{line}\n").as_bytes()).await?;
    let mut out = String::new();
    s.read_to_string(&mut out).await?;
    let v: serde_json::Value = serde_json::from_str(out.trim()).with_context(|| format!("sandhi answered {:?}", out.trim()))?;
    if let Some(e) = v.get("error").and_then(|e| e.as_str()) {
        bail!("{e}");
    }
    Ok(v)
}

/// `ping <name> <count>`: each JSON line as it comes, the last one summing up.
pub async fn ping(socket: &Path, name: &str, count: u32, mut each: impl FnMut(&serde_json::Value)) -> Result<()> {
    if name.is_empty() || name.contains(char::is_whitespace) {
        bail!("{name:?} is not a name");
    }
    let mut s = dial(socket).await?;
    s.write_all(format!("ping {name} {count}\n").as_bytes()).await?;
    loop {
        let line = match read_line(&mut s).await {
            Ok(l) => l,
            Err(_) => return Ok(()),
        };
        let v: serde_json::Value = serde_json::from_str(&line).with_context(|| format!("sandhi answered {line:?}"))?;
        // a probe carries its own `error`; the request's is a line of its own
        if v.get("seq").is_none()
            && let Some(e) = v.get("error").and_then(|e| e.as_str())
        {
            bail!("{e}");
        }
        each(&v);
        if v["done"] == true {
            return Ok(());
        }
    }
}

/// Splices stdin and stdout to `s`, for ssh's `ProxyCommand`, until the peer closes.
pub async fn splice_stdio(s: UnixStream) -> Result<()> {
    let (mut from_peer, mut to_peer) = s.into_split();
    tokio::spawn(async move {
        let _ = tokio::io::copy(&mut tokio::io::stdin(), &mut to_peer).await;
        let _ = to_peer.shutdown().await;
    });
    let mut stdout = tokio::io::stdout();
    tokio::io::copy(&mut from_peer, &mut stdout).await?;
    stdout.flush().await?;
    Ok(())
}
