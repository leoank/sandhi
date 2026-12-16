//! A program reachable by name on a tailnet and over iroh, as an embedder writes one
//! (ADR-0015): it answers `hello` on port 8080 of each of its backends, or with `--dial`
//! says hello to another one and prints the answer.
//!
//! ```text
//! cargo run -p sandhi --example hello --features tailnet,iroh -- --state /tmp/hello \
//!     --tailnet home --hostname hello-a --auth-key ~/.config/ts-key --domain tail1234.ts.net --ephemeral \
//!     --iroh mesh --key ./iroh-key --relay https://relay.example.net/ --peer hello-b=<endpoint id>
//! cargo run -p sandhi --example hello --features tailnet,iroh -- --state /tmp/hello-b \
//!     --tailnet home --hostname hello-b --auth-key ~/.config/ts-key --ephemeral --dial hello-a.home
//! ```

use std::collections::BTreeMap;
use std::time::Duration;

use sandhi::{Builder, Iroh, Node, Secret, Tailnet};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PORT: u16 = 8080;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (builder, backends, dial) = parse(std::env::args().skip(1))?;
    let node = builder.start().await?;
    for b in &backends {
        node.ready(b).await?;
        println!("on {b}");
    }
    match dial {
        Some(name) => say_hello(&node, &name).await,
        None => answer(&node, &backends).await,
    }
}

/// Answers every caller on every backend with a line naming it, until interrupted.
async fn answer(node: &Node, backends: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    for b in backends {
        let mut callers = node.listen(b, PORT).await?;
        let b = b.clone();
        tokio::spawn(async move {
            while let Some(mut call) = callers.recv().await {
                println!("{} called on {b}", call.caller);
                let _ = call.io.write_all(format!("hello, {}, from {b}\n", call.caller).as_bytes()).await;
                let _ = call.io.shutdown().await;
            }
        });
    }
    tokio::signal::ctrl_c().await?;
    Ok(())
}

/// Dials `name`'s port 8080 and prints what it says.
async fn say_hello(node: &Node, name: &str) -> Result<(), Box<dyn std::error::Error>> {
    let mut io = tokio::time::timeout(Duration::from_secs(60), node.dial(name, PORT)).await??;
    let mut answer = String::new();
    io.read_to_string(&mut answer).await?;
    print!("{name} says: {answer}");
    Ok(())
}

/// The node from the arguments: `--state`, then any number of `--tailnet <name>` and
/// `--iroh <name>`, each followed by its settings; `--dial <name>` to call instead of answer.
fn parse(args: impl Iterator<Item = String>) -> Result<(Builder, Vec<String>, Option<String>), String> {
    let mut args = args.peekable();
    let mut builder = Node::builder();
    let (mut backends, mut dial) = (Vec::new(), None);
    let value = |args: &mut std::iter::Peekable<_>, flag: &str| -> Result<String, String> {
        Iterator::next(args).ok_or_else(|| format!("{flag} needs a value"))
    };
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--state" => builder = builder.state_dir(value(&mut args, "--state")?),
            "--dial" => dial = Some(value(&mut args, "--dial")?),
            "--tailnet" => {
                let name = value(&mut args, "--tailnet")?;
                let mut t = Tailnet::default();
                let mut domains = Vec::new();
                while let Some(f) = args.next_if(|a| ["--hostname", "--auth-key", "--domain", "--ephemeral"].contains(&a.as_str())) {
                    match f.as_str() {
                        "--hostname" => t.hostname = Some(value(&mut args, &f)?),
                        "--auth-key" => t.auth_key = Some(Secret::File(value(&mut args, &f)?.into())),
                        "--domain" => domains.push(value(&mut args, &f)?),
                        _ => t.ephemeral = true,
                    }
                }
                builder = builder.tailnet(&name, t);
                for d in domains {
                    builder = builder.domain(&name, &d);
                }
                backends.push(name);
            }
            "--iroh" => {
                let name = value(&mut args, "--iroh")?;
                let (mut key, mut relay, mut peers) = (None, None, BTreeMap::new());
                while let Some(f) = args.next_if(|a| ["--key", "--relay", "--peer"].contains(&a.as_str())) {
                    match f.as_str() {
                        "--key" => key = Some(Secret::File(value(&mut args, &f)?.into())),
                        "--relay" => relay = Some(value(&mut args, &f)?),
                        _ => {
                            let p = value(&mut args, &f)?;
                            let (peer, id) = p.split_once('=').ok_or("--peer is <name>=<endpoint id>")?;
                            peers.insert(peer.to_string(), id.to_string());
                        }
                    }
                }
                let key = key.ok_or("--iroh needs --key")?;
                let relay = relay.ok_or("--iroh needs --relay")?;
                builder = builder.iroh(&name, Iroh { key, relay, peers });
                backends.push(name);
            }
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    Ok((builder, backends, dial))
}
