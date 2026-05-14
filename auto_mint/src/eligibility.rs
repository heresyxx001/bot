use crate::auth::SiweAuth;
use crate::config::{Config, OpenSeaAuthMode};
use crate::wallet_pool::WalletPool;
use anyhow::Result;
use ethers::abi::{encode as abi_encode, Token};
use ethers::types::{Address, U256};
use ethers::utils::keccak256;
use serde::Deserialize;

/// Per-wallet mint plan resolved from eligibility lookup.
#[derive(Clone, Debug)]
pub struct MintPlan {
    pub wallet_index: usize,
    pub address: Address,
    pub eligible: bool,
    pub stage: String,
    pub allowed_qty: u64,
    pub price_wei: U256,
    pub calldata: Vec<u8>,
    pub note: String,
}

#[derive(Debug, Deserialize)]
struct OsEligibility {
    #[serde(default)]
    eligible: bool,
    #[serde(default)]
    stage: Option<String>,
    #[serde(default)]
    quantity: Option<u64>,
    #[serde(default)]
    price_wei: Option<String>,
}

pub async fn resolve_all(cfg: &Config, pool: &WalletPool) -> Result<Vec<MintPlan>> {
    let mut plans = Vec::with_capacity(pool.len());
    for (i, w) in pool.wallets.iter().enumerate() {
        let plan = resolve_one(cfg, i, w.address, &cfg.private_keys[i]).await
            .unwrap_or_else(|e| {
                tracing::warn!("eligibility lookup failed for {:?}: {} — falling back to public mint", w.address, e);
                fallback_plan(cfg, i, w.address)
            });
        tracing::info!(
            "wallet[{}] {:?}  eligible={}  stage={}  qty={}  price={} wei  ({})",
            i, plan.address, plan.eligible, plan.stage, plan.allowed_qty, plan.price_wei, plan.note
        );
        plans.push(plan);
    }
    Ok(plans)
}

async fn resolve_one(cfg: &Config, idx: usize, addr: Address, pk: &str) -> Result<MintPlan> {
    match cfg.opensea_auth {
        OpenSeaAuthMode::None => Ok(fallback_plan(cfg, idx, addr)),
        OpenSeaAuthMode::Cookie => {
            let cookie = cfg.opensea_cookie.as_deref().unwrap_or("");
            let client = SiweAuth::build_client_from_cookies(cookie, Some(&cfg.proxies))?;
            query_opensea(cfg, idx, addr, &client).await
        }
        OpenSeaAuthMode::Siwe => {
            let auth = SiweAuth::new(pk, Some(&cfg.proxies))?;
            let client = auth.authenticate(cfg.chain_id).await?;
            query_opensea(cfg, idx, addr, &client).await
        }
    }
}

async fn query_opensea(cfg: &Config, idx: usize, addr: Address, client: &reqwest::Client) -> Result<MintPlan> {
    // OpenSea drop-eligibility endpoint shape is private and changes; we try the
    // public-ish path and fall back gracefully.
    let url = format!(
        "https://opensea.io/__api/drops/{:#x}/eligibility?walletAddress={:#x}&chainId={}",
        cfg.contract_address, addr, cfg.chain_id
    );
    let resp = client.get(&url)
        .header("origin", "https://opensea.io")
        .header("referer", "https://opensea.io/")
        .send().await?;
    if !resp.status().is_success() {
        anyhow::bail!("OpenSea eligibility {} for {:?}", resp.status(), addr);
    }
    let parsed: OsEligibility = resp.json().await?;
    let qty = parsed.quantity.unwrap_or(cfg.mint_quantity).max(1);
    let price = parsed.price_wei.as_deref()
        .and_then(|s| U256::from_dec_str(s).ok())
        .unwrap_or(cfg.mint_price_wei);
    let stage = parsed.stage.unwrap_or_else(|| "public".into());
    let calldata = build_calldata(cfg, addr, qty)?;
    Ok(MintPlan {
        wallet_index: idx, address: addr,
        eligible: parsed.eligible,
        stage, allowed_qty: qty, price_wei: price,
        calldata, note: "opensea".into(),
    })
}

fn fallback_plan(cfg: &Config, idx: usize, addr: Address) -> MintPlan {
    let qty = cfg.mint_quantity.max(1);
    let calldata = build_calldata(cfg, addr, qty).unwrap_or_default();
    MintPlan {
        wallet_index: idx, address: addr,
        eligible: !calldata.is_empty(),
        stage: "public".into(),
        allowed_qty: qty, price_wei: cfg.mint_price_wei,
        calldata, note: "fallback-public".into(),
    }
}

/// Build calldata for the configured mint function. Supports a few common shapes;
/// for anything else, set MINT_CALLDATA_OVERRIDE.
pub fn build_calldata(cfg: &Config, minter: Address, quantity: u64) -> Result<Vec<u8>> {
    if let Some(o) = &cfg.mint_calldata_override {
        return Ok(o.clone());
    }
    let sig = cfg.mint_function_sig.trim();
    let selector = &keccak256(sig.as_bytes())[..4];

    let args = match sig {
        // mintPublic(uint256) | mint(uint256) | claim(uint256) | publicMint(uint256)
        s if s.ends_with("(uint256)") => abi_encode(&[Token::Uint(U256::from(quantity))]),
        // SeaDrop: mintPublic(address feeRecipient, address minterIfNotPayer, uint256 quantity)
        "mintPublic(address,address,uint256)" => abi_encode(&[
            Token::Address(cfg.contract_address), // feeRecipient = contract itself unless overridden
            Token::Address(minter),               // minterIfNotPayer
            Token::Uint(U256::from(quantity)),
        ]),
        other => anyhow::bail!("Unsupported MINT_FUNCTION_SIG '{}'. Use MINT_CALLDATA_OVERRIDE for custom shapes.", other),
    };

    let mut out = Vec::with_capacity(4 + args.len());
    out.extend_from_slice(selector);
    out.extend_from_slice(&args);
    Ok(out)
}
