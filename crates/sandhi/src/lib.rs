//! sandhi: a program on several networks at once, as Go programs embed tsnet (ADR-0001,
//! ADR-0015). A [`Node`] holds this program's own identity (its dutavas) on each network,
//! its backends; it dials and listens by name, the backend that owns a name carrying the
//! connection, with no daemon, socket or root.
//!
//! ```no_run
//! # async fn example() -> Result<(), Box<dyn std::error::Error>> {
//! use sandhi::{Node, Secret, Tailnet};
//! use tokio::io::AsyncWriteExt;
//!
//! let node = Node::builder()
//!     .state_dir("/var/lib/myapp/sandhi")
//!     .tailnet("home", Tailnet {
//!         hostname: Some("myapp".into()),
//!         auth_key: Some(Secret::File("/run/keys/home-ts".into())),
//!         ..Default::default()
//!     })
//!     .domain("home", "tail1234.ts.net")
//!     .start()
//!     .await?;
//! node.ready("home").await?;
//!
//! // `rogue.home`, `rogue.tail1234.ts.net` and `rogue.home.internal` all name one peer
//! let mut ssh = node.dial("rogue.home", 22).await?;
//! let mut callers = node.listen("home", 8080).await?;
//! while let Some(mut call) = callers.recv().await {
//!     call.io.write_all(format!("hello, {}\n", call.caller).as_bytes()).await?;
//! }
//! # Ok(()) }
//! ```
//!
//! # Features
//! None is on by default; an embedder names what it uses.
//!
//! | feature   | adds                                                              | costs (EXP-20261216-dj0xab) |
//! |-----------|-------------------------------------------------------------------|-----------------------------|
//! | `tailnet` | [`Tailnet`] backends: an embedded tsnet identity (libtailscale)   | 5 crates, +20 MB            |
//! | `iroh`    | [`Iroh`] backends: sandhi to sandhi by endpoint id                | 227 crates, +11 MB          |
//! | `dns`     | [`Node::serve_dns`]: the backends' names answered for the system  | 43 crates, +0.4 MB          |
//! | `tun`     | [`Node::serve_tun`]: every port of every peer by its address      | 43 crates, +0.4 MB          |
//! | `policy`  | the [`rules`] in Cedar policies, beside the plain allow-list       | 98 crates, +6.1 MB (EXP-20261216-j82pqe) |
//! | `hub`     | the rules from sandhi-hub's signed bundles (`rules::hub`)          | ed25519-dalek, shared with iroh |
//!
//! The core (30 crates, 0.7 MB) has the node, the [`Backend`] trait for backends of an
//! embedder's own, the [`rules`] of who may talk to whom (an allow-list; deny by default),
//! inbound forwards, the control socket ([`Node::serve_control`], what the
//! `sandhi` command talks to, and [`client`]) and the TOML [`config`] file.
//!
//! The `tailnet` feature links libtailscale's static archive, found through
//! `LIBTAILSCALE_LIB_DIR`; sandhi's flake builds it (`packages.libtailscale`).

#![warn(missing_docs)]

pub mod backend;
pub mod client;
pub mod config;
mod node;
pub mod rules;

// The insides, public for sandhi's own command and tests only: not the library's API.
#[doc(hidden)]
pub mod addresses;
#[doc(hidden)]
pub mod daemon;
#[cfg(feature = "dns")]
#[doc(hidden)]
pub mod dns;
#[doc(hidden)]
pub mod frontend;
#[doc(hidden)]
pub mod peers;
#[doc(hidden)]
pub mod router;
#[cfg(feature = "tun")]
#[doc(hidden)]
pub mod tun;

pub use backend::{Backend, BoxDatagrams, BoxIo, Datagrams, Inbound, InboundUdp, Peer, PeerInfo, PeerPath, Probe};
pub use config::{Config, Forward, Protocol, TunConfig};
pub use node::{Builder, Error, Iroh, Node, Secret, Tailnet, bind_control};
