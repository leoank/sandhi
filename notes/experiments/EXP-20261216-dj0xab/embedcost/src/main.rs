//! EXP-20261216-dj0xab: each piece's entry point is called behind an argument never given,
//! so the linker keeps what an embedder using it would ship.

use std::sync::Arc;

#[derive(serde::Serialize, serde::Deserialize, Debug, Default)]
struct Settings {
    name: String,
    port: u16,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let go = std::env::args().any(|a| a == "--really");
    // the core: a task, a channel, bytes, a log line
    let (tx, mut rx) = tokio::sync::mpsc::channel::<bytes::Bytes>(1);
    tokio::spawn(async move { tx.send(bytes::Bytes::from_static(b"x")).await });
    let _ = futures::future::join(async { rx.recv().await }, async {}).await;
    tracing::info!(go, "embedcost");
    if !go {
        return Ok(());
    }

    #[cfg(feature = "iroh")]
    {
        let ep = iroh::Endpoint::builder(iroh::endpoint::presets::N0)
            .secret_key(iroh::SecretKey::generate())
            .clear_address_lookup()
            .bind()
            .await?;
        let c = ep.connect(ep.id(), b"x").await?;
        let (mut s, _r) = c.open_bi().await?;
        s.write_all(b"x").await?;
    }
    #[cfg(feature = "tailnet")]
    {
        let t = sandhi_tailnet::Tailnet::start(sandhi_tailnet::Options {
            name: "x".into(),
            dir: "/nonexistent".into(),
            hostname: "x".into(),
            authkey: None,
            ephemeral: true,
            give_up_after: None,
            stall_after: None,
        })
        .await?;
        let _ = t.dial("x:1").await?;
    }
    #[cfg(feature = "tun")]
    {
        let dev = Arc::new(unsafe { tun_rs::AsyncDevice::from_fd(3)? });
        let (stack, runner, _udp, _tcp) = netstack_smoltcp::StackBuilder::default()
            .enable_tcp(true)
            .enable_udp(true)
            .build()?;
        if let Some(r) = runner {
            tokio::spawn(r);
        }
        let _ = (dev.recv(&mut [0u8; 1500]).await, stack);
    }
    #[cfg(feature = "dns")]
    {
        let m = hickory_proto::op::Message::from_vec(&[0u8; 12])?;
        let _ = m.to_vec()?;
    }
    #[cfg(feature = "control")]
    {
        let v: serde_json::Value = serde_json::from_str("{}")?;
        let _: Settings = serde_json::from_value(v)?;
    }
    #[cfg(feature = "config")]
    {
        let _: Settings = toml::from_str("name = 'x'\nport = 1")?;
    }
    #[cfg(feature = "cli")]
    {
        #[derive(clap::Parser)]
        struct Args {
            #[arg(long)]
            really: bool,
        }
        let _ = <Args as clap::Parser>::parse();
        tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).init();
    }
    let _ = Arc::new(Settings::default());
    Ok(())
}
