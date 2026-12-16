//! EXP-20261216-j82pqe, Q5: the core of 8.1's embedcost, and with `cedar` a policy parsed,
//! validated and decided (behind an argument never given, so the linker keeps it).

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let (tx, mut rx) = tokio::sync::mpsc::channel::<bytes::Bytes>(1);
    tokio::spawn(async move { tx.send(bytes::Bytes::from_static(b"x")).await });
    let _ = futures::future::join(async { rx.recv().await }, async {}).await;
    tracing::info!("cedarsize");
    if !std::env::args().any(|a| a == "--really") {
        return Ok(());
    }
    #[cfg(feature = "cedar")]
    {
        use cedar_policy::*;
        let (schema, _) = Schema::from_cedarschema_str("entity M; action a appliesTo { principal: M, resource: M };")?;
        let set: PolicySet = "permit(principal, action, resource);".parse()?;
        let _ = Validator::new(schema.clone()).validate(&set, ValidationMode::Strict);
        let m: EntityUid = r#"M::"x""#.parse()?;
        let a: EntityUid = r#"Action::"a""#.parse()?;
        let r = Request::new(m.clone(), a, m, Context::empty(), Some(&schema))?;
        let _ = Authorizer::new().is_authorized(&r, &set, &Entities::empty());
    }
    Ok(())
}
