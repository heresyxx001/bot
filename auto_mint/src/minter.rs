use crate::config::Config;
use crate::eligibility::MintPlan;
use crate::wallet_pool::WalletPool;
use anyhow::{Context, Result};
use ethers::middleware::Middleware;
use ethers::providers::{Http, Provider};
use ethers::signers::Signer;
use ethers::types::transaction::eip2718::TypedTransaction;
use ethers::types::{Address, Bytes, Eip1559TransactionRequest, H256, U256, U64};
use std::sync::Arc;
use std::time::Instant;

pub struct PreSignedTx {
    pub wallet_index: usize,
    pub address: Address,
    pub raw: Bytes,
    pub hash: H256,
}

pub struct DispatchResult {
    pub wallet: Address,
    pub outcome: Result<H256>,
    pub sent_in_us: u128,
}

pub async fn prebuild(
    cfg: &Config,
    pool: &WalletPool,
    plans: &[MintPlan],
) -> Result<Vec<PreSignedTx>> {
    let max_priority = U256::from(cfg.priority_fee_gwei) * U256::exp10(9);
    let max_fee      = U256::from(cfg.max_fee_gwei) * U256::exp10(9);
    let chain_id = U64::from(cfg.chain_id);

    let mut out = Vec::with_capacity(plans.len());
    for plan in plans {
        let entry = &pool.wallets[plan.wallet_index];
        let value = plan.price_wei.checked_mul(U256::from(plan.allowed_qty))
            .context("price * qty overflow")?;

        let tx = Eip1559TransactionRequest {
            from: Some(entry.address),
            to: Some(cfg.contract_address.into()),
            gas: Some(U256::from(cfg.gas_limit)),
            value: Some(value),
            data: Some(Bytes::from(plan.calldata.clone())),
            nonce: Some(entry.nonce),
            access_list: Default::default(),
            max_priority_fee_per_gas: Some(max_priority),
            max_fee_per_gas: Some(max_fee),
            chain_id: Some(chain_id),
        };
        let typed: TypedTransaction = tx.into();
        let sig = entry.wallet.sign_transaction(&typed).await?;
        let raw = typed.rlp_signed(&sig);
        let hash = typed.hash(&sig);
        tracing::info!(
            "pre-signed tx wallet={:?} nonce={} value={} qty={} hash={:?}",
            entry.address, entry.nonce, value, plan.allowed_qty, hash
        );
        out.push(PreSignedTx { wallet_index: plan.wallet_index, address: entry.address, raw, hash });
    }
    Ok(out)
}

pub async fn dispatch(cfg: &Config, prebuilt: Arc<Vec<PreSignedTx>>) -> Vec<DispatchResult> {
    // Build provider list once.
    let providers: Vec<Arc<Provider<Http>>> = cfg.rpc_urls.iter()
        .filter_map(|u| Provider::<Http>::try_from(u.as_str()).ok().map(Arc::new))
        .collect();

    let mut handles = Vec::with_capacity(prebuilt.len());
    for tx in prebuilt.iter() {
        let providers = providers.clone();
        let raw = tx.raw.clone();
        let hash = tx.hash;
        let addr = tx.address;
        handles.push(tokio::spawn(async move {
            let started = Instant::now();
            let outcome = race_send(&providers, raw).await.map(|_| hash);
            DispatchResult {
                wallet: addr,
                outcome,
                sent_in_us: started.elapsed().as_micros(),
            }
        }));
    }
    let mut results = Vec::with_capacity(handles.len());
    for h in handles {
        match h.await {
            Ok(r) => results.push(r),
            Err(e) => results.push(DispatchResult {
                wallet: Address::zero(),
                outcome: Err(anyhow::anyhow!("join error: {e}")),
                sent_in_us: 0,
            }),
        }
    }
    results
}

/// Send the same raw tx to every RPC concurrently. First success wins; the rest
/// will return "already known" / "nonce too low" which we treat as success too.
async fn race_send(providers: &[Arc<Provider<Http>>], raw: Bytes) -> Result<H256> {
    use futures::future::FutureExt;
    let futs: Vec<_> = providers.iter().map(|p| {
        let p = p.clone();
        let raw = raw.clone();
        async move {
            let pending = p.send_raw_transaction(raw).await?;
            anyhow::Ok(*pending)
        }.boxed()
    }).collect();

    let mut errs: Vec<String> = Vec::new();
    let mut futs = futs;
    while !futs.is_empty() {
        let (res, _idx, rest) = futures::future::select_all(futs).await;
        futs = rest;
        match res {
            Ok(h) => return Ok(h),
            Err(e) => {
                let msg = e.to_string();
                if is_benign(&msg) {
                    tracing::debug!("benign rpc response: {}", msg);
                } else {
                    errs.push(msg);
                }
            }
        }
    }
    Err(anyhow::anyhow!("all RPCs failed: {}", errs.join(" | ")))
}

fn is_benign(msg: &str) -> bool {
    let m = msg.to_lowercase();
    m.contains("already known") || m.contains("nonce too low") || m.contains("known transaction")
}
