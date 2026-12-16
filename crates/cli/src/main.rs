//! `sandhi`: the daemon and the command that talks to it (ADR-0015), on the sandhi library.

mod show;

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use sandhi::config::{self, Config};
use show::{Paint, PingTally};

/// One machine on several networks at once.
#[derive(Parser)]
#[command(name = "sandhi", version)]
struct Cli {
    /// The config file [default: $XDG_CONFIG_HOME/sandhi/config.toml]
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the daemon: every backend's dutavas, the inbound forwards and the control socket.
    Up,
    /// Connect stdin and stdout to <host>:<port> through the backend that owns <host>; for
    /// ssh's ProxyCommand: `ProxyCommand sandhi connect %h %p`.
    Connect { host: String, port: u16 },
    /// The backends and the front ends, a line each.
    Status {
        #[command(flatten)]
        out: Out,
    },
    /// Each backend in full: state, addresses, peers, domains, own names, forwards, problems.
    Backends {
        #[command(flatten)]
        out: Out,
    },
    /// The machines on every backend (or one), with status, path and traffic.
    Peers {
        /// Only this backend's.
        #[arg(long, short)]
        backend: Option<String>,
        #[command(flatten)]
        out: Out,
    },
    /// One machine in full: a name a backend owns (`ghost001.tail1234.ts.net`,
    /// `ghost001.leoank.internal`) or a bare label, looked for on every backend.
    Peer {
        name: String,
        #[command(flatten)]
        out: Out,
    },
    /// Probes the path to a machine, once a second until it goes direct or <count> probes,
    /// each saying which way it went: straight to the peer, or through a relay.
    Ping {
        name: String,
        #[arg(long, short, default_value_t = 10)]
        count: u32,
        #[command(flatten)]
        out: Out,
    },
    /// The front ends (control socket, DNS, the TUN, inbound forwards): state, detail and
    /// counters since start.
    Frontends {
        #[command(flatten)]
        out: Out,
    },
    /// An iroh backend's secret keys (ADR-0014).
    Key {
        #[command(subcommand)]
        command: KeyCommand,
    },
}

#[derive(Subcommand)]
enum KeyCommand {
    /// Write a fresh secret key into <file>, which must be absent or empty, and print its
    /// endpoint id, never the key. As agenix's editor, so the key goes straight into the
    /// secret: `EDITOR="sandhi key new" agenix edit <secret>.age`.
    New { file: PathBuf },
    /// Print the endpoint id of the secret key in <file> (`-`: standard input).
    Id { file: PathBuf },
}

#[derive(clap::Args)]
struct Out {
    /// Print the daemon's JSON as it came.
    #[arg(long)]
    json: bool,
}

/// Asks the daemon `line` and prints its answer, as JSON or through `show`.
async fn print(socket: &std::path::Path, line: &str, out: Out, show: fn(&serde_json::Value, Paint) -> String) -> Result<()> {
    let v = sandhi::client::request(socket, line).await?;
    if out.json {
        println!("{v}");
    } else {
        print!("{}", show(&v, Paint::stdout()));
    }
    Ok(())
}

/// How long the way out waits for the runtime's blocking threads.
const SHUTDOWN_LIMIT: Duration = Duration::from_secs(5);

fn main() -> Result<()> {
    let rt = tokio::runtime::Runtime::new()?;
    let result = rt.block_on(cli());
    // A join that tsnet keeps waiting on stays in `tailscale_up` on the blocking pool, and a
    // runtime dropped the usual way waits for it forever: the daemon then outlived SIGTERM
    // ([[EXP-20261127-jwk3y3]]). Give the blocking threads a few seconds, then leave.
    rt.shutdown_timeout(SHUTDOWN_LIMIT);
    result
}

async fn cli() -> Result<()> {
    let cli = Cli::parse();
    let quiet = !matches!(cli.command, Command::Up);
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("SANDHI_LOG")
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(if quiet { "warn" } else { "info" })),
        )
        .init();
    if let Command::Key { command } = &cli.command {
        let id = match command {
            KeyCommand::New { file } => sandhi::backend::iroh::new_key(file)?,
            KeyCommand::Id { file } if file.as_os_str() == "-" => {
                let mut raw = Vec::new();
                std::io::Read::read_to_end(&mut std::io::stdin(), &mut raw)?;
                sandhi::backend::iroh::key_id(&raw)?
            }
            KeyCommand::Id { file } => {
                let raw = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
                sandhi::backend::iroh::key_id(&raw).with_context(|| format!("the key in {}", file.display()))?
            }
        };
        println!("{id}");
        return Ok(());
    }
    let config = Config::load(&cli.config.unwrap_or_else(config::default_path))?;
    match cli.command {
        Command::Up => up(config).await,
        Command::Connect { host, port } => {
            let s = sandhi::client::connect(&config.socket(), &host, port).await?;
            sandhi::client::splice_stdio(s).await?;
            // Tokio's stdin reader may still be blocked in a read; leave without waiting.
            std::process::exit(0)
        }
        Command::Status { out } => print(&config.socket(), "status", out, show::status).await,
        Command::Backends { out } => print(&config.socket(), "backends", out, show::backends).await,
        Command::Peers { backend, out } => {
            let line = match backend {
                Some(b) => format!("peers {b}"),
                None => "peers".into(),
            };
            print(&config.socket(), &line, out, show::peers).await
        }
        Command::Peer { name, out } => print(&config.socket(), &format!("peer {name}"), out, show::peer).await,
        Command::Frontends { out } => print(&config.socket(), "frontends", out, show::frontends).await,
        Command::Ping { name, count, out } => {
            let mut answered = false;
            let paint = Paint::stdout();
            let mut tally = PingTally::default();
            if !out.json {
                println!("{}", show::ping_head(&name, paint));
            }
            sandhi::client::ping(&config.socket(), &name, count, |v| {
                if out.json {
                    println!("{v}");
                } else {
                    println!("{}", show::ping_line(v, &mut tally, paint));
                }
                if v["done"] == true {
                    answered = v["answered"].as_u64().unwrap_or(0) > 0;
                }
            })
            .await?;
            if !answered {
                std::process::exit(1);
            }
            Ok(())
        }
        Command::Key { .. } => unreachable!("answered above"),
    }
}

/// `sandhi up` (ADR-0015): the node the config describes, its control socket, the TUN and
/// DNS, until SIGTERM or ^C. Without the TUN or DNS, `sandhi connect` still works: either
/// failing is logged, not fatal.
async fn up(config: Config) -> Result<()> {
    let socket = config.socket();
    let listener = sandhi::bind_control(&socket)?;
    let node = sandhi::Builder::from_config(&config)?.start().await?;
    // Each hung tailnet start left a thread blocked for good; a new process starts clean, and
    // the service manager starts one (launchd KeepAlive, systemd Restart).
    for name in node.backends() {
        let node = node.clone();
        tokio::spawn(async move {
            if let Err(e @ sandhi::Error::Hung { .. }) = node.ready(&name).await {
                tracing::error!(error = %e, "exiting for the service manager to start sandhi again");
                std::process::exit(75);
            }
        });
    }
    if let Some(t) = &config.tun
        && let Err(e) = node.serve_tun(t)
    {
        tracing::error!(error = %e, "no TUN front end");
    }
    if let Err(e) = node.serve_dns(config.dns()).await {
        tracing::error!(error = %e, "cannot answer DNS");
    }
    tracing::info!(socket = %socket.display(), "listening");
    let result = tokio::select! {
        r = node.serve_control(listener, &socket) => r.map_err(Into::into),
        _ = shutdown() => Ok(()),
    };
    let _ = std::fs::remove_file(&socket);
    result
}

async fn shutdown() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate()).expect("a SIGTERM handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
}
