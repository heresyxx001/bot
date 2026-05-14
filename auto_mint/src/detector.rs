use crate::config::Config;
use crate::wallet_pool::WalletPool;
use anyhow::Result;
use ethers::abi::{decode, ParamType, Token};
use ethers::middleware::Middleware;
use ethers::providers::Provider;
use ethers::providers::Http;
use ethers::types::{Address, BlockNumber, Bytes, U256};
use ethers::utils::keccak256;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::time::sleep;

#[derive(Debug, Clone)]
pub struct TriggerEvent {
    pub source: String,
    pub fired_at_unix_ms: u128,
}

pub async fn wait_for_trigger(cfg: &Config, pool: &WalletPool) -> Result<TriggerEvent> {
    if let Some(ts) = cfg.trigger_at_timestamp {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        if ts > now {
            let wait = ts - now;
            tracing::info!("Trigger scheduled at unix {} (in {}s)", ts, wait);
            sleep(Duration::from_secs(wait)).await;
            return Ok(stamp("scheduled"));
        }
    }

    let strategies = cfg.trigger_strategies.clone();
    if strategies.is_empty() {
        tracing::warn!("No trigger strategies configured — firing immediately.");
        return Ok(stamp("immediate"));
    }

    let interval = Duration::from_millis(cfg.poll_interval_ms);
    let provider = pool.primary.clone();
    let contract = cfg.contract_address;

    tracing::info!("Polling trigger strategies {:?} every {}ms", strategies, cfg.poll_interval_ms);
    let start = Instant::now();
    loop {
        // Run all strategies in parallel each tick — first to be true wins.
        let mut futs = Vec::new();
        for s in &strategies {
            futs.push(check_strategy(s.clone(), provider.clone(), contract));
        }
        let results = futures::future::join_all(futs).await;
        for (s, ok) in strategies.iter().zip(results.iter()) {
            match ok {
                Ok(true) => return Ok(stamp(s)),
                Ok(false) => {}
                Err(e) => tracing::debug!("strategy {} probe error: {}", s, e),
            }
        }
        if start.elapsed().as_secs() % 30 == 0 {
            tracing::debug!("still polling... {}s elapsed", start.elapsed().as_secs());
        }
        sleep(interval).await;
    }
}

fn stamp(src: &str) -> TriggerEvent {
    TriggerEvent {
        source: src.to_string(),
        fired_at_unix_ms: SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis(),
    }
}

async fn check_strategy(name: String, provider: Arc<Provider<Http>>, contract: Address) -> Result<bool> {
    match name.as_str() {
        "paused"           => probe_bool(&provider, contract, "paused()").await.map(|v| !v),
        "is_active"        => {
            // try isActive() then mintActive()
            if let Ok(v) = probe_bool(&provider, contract, "isActive()").await { return Ok(v); }
            probe_bool(&provider, contract, "mintActive()").await
        }
        "sale_start_time"  => {
            // saleStartTime() <= block.timestamp
            let t = probe_uint(&provider, contract, "saleStartTime()").await?;
            let now = provider.get_block(BlockNumber::Latest).await?
                .and_then(|b| Some(b.timestamp)).unwrap_or_else(|| U256::from(0));
            Ok(t <= now && !t.is_zero())
        }
        "sea_drop_public"  => sea_drop_public_active(&provider, contract).await,
        "os_api"           => Ok(false), // placeholder; toggle externally if you want OpenSea polling
        _                  => Ok(false),
    }
}

async fn call_view(provider: &Provider<Http>, contract: Address, sig: &str) -> Result<Bytes> {
    let selector = &keccak256(sig.as_bytes())[..4];
    let req = ethers::types::TransactionRequest::default()
        .to(contract)
        .data(Bytes::from(selector.to_vec()));
    let tx = ethers::types::transaction::eip2718::TypedTransaction::Legacy(req);
    Ok(provider.call(&tx, None).await?)
}

async fn probe_bool(provider: &Provider<Http>, contract: Address, sig: &str) -> Result<bool> {
    let raw = call_view(provider, contract, sig).await?;
    if raw.0.is_empty() { return Ok(false); }
    let toks = decode(&[ParamType::Bool], &raw)?;
    match toks.into_iter().next() {
        Some(Token::Bool(b)) => Ok(b),
        _ => Ok(false),
    }
}

async fn probe_uint(provider: &Provider<Http>, contract: Address, sig: &str) -> Result<U256> {
    let raw = call_view(provider, contract, sig).await?;
    if raw.0.is_empty() { return Ok(U256::zero()); }
    let toks = decode(&[ParamType::Uint(256)], &raw)?;
    match toks.into_iter().next() {
        Some(Token::Uint(u)) => Ok(u),
        _ => Ok(U256::zero()),
    }
}

/// SeaDrop pattern: ISeaDrop.getPublicDrop(address nft) returns (PublicDrop)
/// where PublicDrop has fields including mintPrice, startTime, endTime, maxTotal, feeBps, restrictFeeRecipients.
/// We probe the well-known SeaDrop deployment at 0x00005EA00Ac477B1030CE78506496e8C2dE24bf5.
async fn sea_drop_public_active(provider: &Provider<Http>, contract: Address) -> Result<bool> {
    const SEA_DROP: &str = "0x00005EA00Ac477B1030CE78506496e8C2dE24bf5";
    let sea_drop: Address = SEA_DROP.parse().unwrap();
    let selector = &keccak256(b"getPublicDrop(address)")[..4];
    let mut data = Vec::with_capacity(4 + 32);
    data.extend_from_slice(selector);
    data.extend_from_slice(&ethers::abi::encode(&[Token::Address(contract)]));

    let req = ethers::types::TransactionRequest::default()
        .to(sea_drop)
        .data(Bytes::from(data));
    let tx = ethers::types::transaction::eip2718::TypedTransaction::Legacy(req);
    let raw = provider.call(&tx, None).await?;
    if raw.0.is_empty() { return Ok(false); }

    // PublicDrop struct shape (varies slightly between versions); decode best-effort.
    // (uint80 mintPrice, uint48 startTime, uint48 endTime, uint16 maxTotalMintableByWallet, uint16 feeBps, bool restrictFeeRecipients)
    let toks = decode(&[
        ParamType::Uint(80), ParamType::Uint(48), ParamType::Uint(48),
        ParamType::Uint(16), ParamType::Uint(16), ParamType::Bool,
    ], &raw).ok();
    let Some(toks) = toks else { return Ok(false); };
    let start = match toks.get(1) { Some(Token::Uint(u)) => u.as_u64(), _ => 0 };
    let end   = match toks.get(2) { Some(Token::Uint(u)) => u.as_u64(), _ => 0 };
    let now = provider.get_block(BlockNumber::Latest).await?
        .map(|b| b.timestamp.as_u64()).unwrap_or(0);
    Ok(start != 0 && now >= start && (end == 0 || now < end))
}
