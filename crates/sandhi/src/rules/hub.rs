//! What sandhi-hub hands a node (ADR-0016, the `hub` feature): the node's slice of the rules,
//! with a version, signed by the hub's key. A node trusts the hub key in its config file
//! alone, takes only a newer bundle made for it, keeps the last one in its state directory
//! and decides from it while the hub is away. The hub never decides a flow.

use anyhow::{Context, Result, bail};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};

use super::RouterConfig;

/// A node's rules as the hub hands them.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bundle {
    /// Newer bundles have higher versions; a node refuses one not newer than its own.
    pub version: u64,
    /// The machine it is for: the node's `[router] this`.
    pub node: String,
    /// The rules: mode, machines, tags and allow entries. `hub` and `policies` (paths) are
    /// not given here: the trust anchor is the node's own, the policies come inline.
    pub router: RouterConfig,
    /// Cedar policies, by name (the `policy` feature).
    #[serde(default)]
    pub policies: Vec<Policy>,
}

/// One Cedar policy text in a bundle.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Its name, as decisions name it (`<name>#<n>`).
    pub name: String,
    /// The policies.
    pub text: String,
}

/// A bundle and the hub's signature over it, as it travels and is kept.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signed {
    /// The bundle's JSON, exactly as signed.
    pub bundle: String,
    /// The hub's ed25519 signature over `bundle`, hex.
    pub signature: String,
}

impl Bundle {
    /// Signs the bundle with the hub's key (what sandhi-hub does).
    pub fn sign(&self, key: &SigningKey) -> Result<Signed> {
        let bundle = serde_json::to_string(self)?;
        let signature = hex(&key.sign(bundle.as_bytes()).to_bytes());
        Ok(Signed { bundle, signature })
    }
}

/// The bundle in `signed` if the hub key `key` (hex) signed it, made for `node`, and it
/// changes nothing it may not.
pub fn verify(signed: &Signed, key: &str, node: Option<&str>) -> Result<Bundle> {
    let key: [u8; 32] = unhex(key).context("the hub key")?.try_into().map_err(|_| anyhow::anyhow!("the hub key is not 32 bytes"))?;
    let key = VerifyingKey::from_bytes(&key).context("the hub key")?;
    let sig: [u8; 64] =
        unhex(&signed.signature).context("the signature")?.try_into().map_err(|_| anyhow::anyhow!("the signature is not 64 bytes"))?;
    key.verify(signed.bundle.as_bytes(), &Signature::from_bytes(&sig)).context("the bundle is not signed by the hub's key")?;
    let bundle: Bundle = serde_json::from_str(&signed.bundle).context("the bundle")?;
    if let Some(node) = node
        && bundle.node != node
    {
        bail!("the bundle is for {}, not {node}", bundle.node);
    }
    if bundle.router.hub.is_some() {
        bail!("a bundle may not name a hub key: the node's own config does");
    }
    if !bundle.router.policies.is_empty() {
        bail!("a bundle gives its policies inline, not as files");
    }
    Ok(bundle)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Result<Vec<u8>> {
    let s = s.trim();
    if !s.is_ascii() || !s.len().is_multiple_of(2) {
        bail!("not hex");
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).context("not hex")).collect()
}

/// The hub's public key, hex, for a node's config: for tests and the hub's own tooling.
pub fn public_hex(key: &SigningKey) -> String {
    hex(key.verifying_key().as_bytes())
}
