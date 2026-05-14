mod auth;
mod config;
mod detector;
mod eligibility;
mod minter;
mod wallet_pool;

use anyhow::{Context, Result};
use std::sync::Arc;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<()> {
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .with_target(false)
        .init();

    let cfg = config::Config::from_env().context("loading config from env")?;
    tracing::info!("Loaded config: chain_id={} contract={:?} wallets={} rpcs={}",
        cfg.chain_id, cfg.contract_address, cfg.private_keys.len(), cfg.rpc_urls.len());

    // 1. Build wallet pool with prefetched nonces + EIP-1559 gas template.
    let pool = wallet_pool::WalletPool::init(&cfg).await?;
    tracing::info!("Wallet pool ready ({} wallets)", pool.len());

    // 2. Per-wallet eligibility (OpenSea API + on-chain stats). Caches calldata.
    let plans = eligibility::resolve_all(&cfg, &pool).await?;
    let eligible: Vec<_> = plans.into_iter().filter(|p| p.eligible).collect();
    tracing::info!("Eligible wallets: {}/{}", eligible.len(), pool.len());
    if eligible.is_empty() {
        anyhow::bail!("No wallets eligible to mint — aborting.");
    }

    // 3. Pre-build signed tx envelopes for fastest dispatch.
    let prebuilt = Arc::new(minter::prebuild(&cfg, &pool, &eligible).await?);
    tracing::info!("Pre-built {} signed mint txs", prebuilt.len());

    // 4. Auto-detect trigger.
    let trigger = detector::wait_for_trigger(&cfg, &pool).await?;
    tracing::warn!("TRIGGER FIRED via {:?} at unix={}", trigger.source, trigger.fired_at_unix_ms);

    // 5. Concurrent broadcast across all RPCs + wallets.
    let started = std::time::Instant::now();
    let results = minter::dispatch(&cfg, prebuilt.clone()).await;
    let elapsed = started.elapsed();
    tracing::warn!("Dispatch completed in {} ms", elapsed.as_millis());

    let mut ok = 0;
    for r in &results {
        match &r.outcome {
            Ok(hash) => {
                tracing::info!("OK  wallet={} tx={:?} sent_in={}us", r.wallet, hash, r.sent_in_us);
                ok += 1;
            }
            Err(e) => tracing::error!("ERR wallet={} err={}", r.wallet, e),
        }
    }
    tracing::warn!("Final: {} succeeded / {} attempted", ok, results.len());
    Ok(())
}
