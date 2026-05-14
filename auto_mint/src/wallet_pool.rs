use crate::config::Config;
use anyhow::{Context, Result};
use ethers::middleware::Middleware;
use ethers::providers::{Http, Provider};
use ethers::signers::{LocalWallet, Signer};
use ethers::types::{Address, U256};
use std::sync::Arc;
use std::time::Duration;

pub struct WalletEntry {
    pub wallet: LocalWallet,
    pub address: Address,
    pub nonce: U256,
}

pub struct WalletPool {
    pub wallets: Vec<WalletEntry>,
    pub providers: Vec<Arc<Provider<Http>>>,
    pub primary: Arc<Provider<Http>>,
}

impl WalletPool {
    pub async fn init(cfg: &Config) -> Result<Self> {
        // Build all HTTP providers; race-pick the lowest-latency one as primary.
        let mut providers = Vec::with_capacity(cfg.rpc_urls.len());
        for url in &cfg.rpc_urls {
            let p = Provider::<Http>::try_from(url.as_str())
                .with_context(|| format!("invalid RPC url {}", url))?
                .interval(Duration::from_millis(50));
            providers.push(Arc::new(p));
        }
        let primary = pick_fastest(&providers).await?;
        tracing::info!("Primary RPC selected ({} of {})", 1, providers.len());

        // Parse wallets, attach chain_id, prefetch pending nonces in parallel.
        let mut wallets = Vec::with_capacity(cfg.private_keys.len());
        for pk in &cfg.private_keys {
            let w: LocalWallet = pk.parse::<LocalWallet>()
                .context("invalid private key")?
                .with_chain_id(cfg.chain_id);
            wallets.push(w);
        }

        let nonce_futs = wallets.iter().map(|w| {
            let p = primary.clone();
            let addr = w.address();
            async move { p.get_transaction_count(addr, None).await }
        });
        let nonces = futures::future::join_all(nonce_futs).await;

        let mut entries = Vec::with_capacity(wallets.len());
        for (w, n) in wallets.into_iter().zip(nonces.into_iter()) {
            let nonce = n.with_context(|| "fetch nonce")?;
            tracing::info!("wallet {:?} nonce={}", w.address(), nonce);
            let address = w.address();
            entries.push(WalletEntry { wallet: w, address, nonce });
        }

        Ok(Self { wallets: entries, providers, primary })
    }

    pub fn len(&self) -> usize { self.wallets.len() }
}

async fn pick_fastest(providers: &[Arc<Provider<Http>>]) -> Result<Arc<Provider<Http>>> {
    use futures::future::FutureExt;
    let mut futs: Vec<_> = providers.iter().enumerate().map(|(i, p)| {
        let p = p.clone();
        async move {
            let t = std::time::Instant::now();
            let _ = p.get_block_number().await?;
            anyhow::Ok((i, t.elapsed()))
        }.boxed()
    }).collect();
    let mut best: Option<(usize, std::time::Duration)> = None;
    while !futs.is_empty() {
        let (res, _idx, rest) = futures::future::select_all(futs).await;
        futs = rest;
        if let Ok((i, d)) = res {
            best = Some(match best {
                Some((bi, bd)) if bd <= d => (bi, bd),
                _ => (i, d),
            });
        }
    }
    let (idx, _) = best.context("no working RPC endpoint")?;
    Ok(providers[idx].clone())
}
