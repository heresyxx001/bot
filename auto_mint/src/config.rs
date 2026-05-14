use anyhow::{anyhow, Context, Result};
use ethers::types::{Address, U256};
use std::env;
use std::str::FromStr;

#[derive(Clone, Debug)]
pub struct Config {
    pub private_keys: Vec<String>,
    pub rpc_urls: Vec<String>,
    pub ws_url: Option<String>,
    pub chain_id: u64,

    pub contract_address: Address,

    pub mint_function_sig: String,
    pub mint_quantity: u64,
    pub mint_price_wei: U256,
    pub mint_calldata_override: Option<Vec<u8>>,

    pub priority_fee_gwei: u64,
    pub max_fee_gwei: u64,
    pub gas_limit: u64,

    pub trigger_strategies: Vec<String>,
    pub poll_interval_ms: u64,
    pub trigger_at_timestamp: Option<u64>,

    pub opensea_auth: OpenSeaAuthMode,
    pub opensea_cookie: Option<String>,
    pub proxies: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenSeaAuthMode {
    Siwe,
    Cookie,
    None,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let private_keys = csv_env("WALLET_PRIVATE_KEYS")?;
        if private_keys.is_empty() {
            return Err(anyhow!("WALLET_PRIVATE_KEYS is empty"));
        }

        let rpc_urls = csv_env("RPC_URLS")?;
        if rpc_urls.is_empty() {
            return Err(anyhow!("RPC_URLS is empty"));
        }

        let ws_url = env::var("WS_URL").ok().filter(|s| !s.is_empty());
        let chain_id: u64 = req_env("CHAIN_ID")?.parse().context("CHAIN_ID")?;

        let contract_address = Address::from_str(&req_env("CONTRACT_ADDRESS")?)
            .context("CONTRACT_ADDRESS")?;

        let mint_function_sig = req_env("MINT_FUNCTION_SIG").unwrap_or_else(|_| "mintPublic(uint256)".to_string());
        let mint_quantity: u64 = env::var("MINT_QUANTITY").unwrap_or_else(|_| "1".into()).parse()?;
        let mint_price_wei = U256::from_dec_str(
            &env::var("MINT_PRICE_WEI").unwrap_or_else(|_| "0".into())
        ).context("MINT_PRICE_WEI")?;

        let mint_calldata_override = env::var("MINT_CALLDATA_OVERRIDE")
            .ok()
            .filter(|s| !s.is_empty())
            .map(|s| {
                let s = s.trim_start_matches("0x");
                hex::decode(s).context("MINT_CALLDATA_OVERRIDE hex")
            })
            .transpose()?;

        let priority_fee_gwei: u64 = env::var("PRIORITY_FEE_GWEI").unwrap_or_else(|_| "2".into()).parse()?;
        let max_fee_gwei: u64 = env::var("MAX_FEE_GWEI").unwrap_or_else(|_| "50".into()).parse()?;
        let gas_limit: u64 = env::var("GAS_LIMIT").unwrap_or_else(|_| "250000".into()).parse()?;

        let trigger_strategies = csv_env("TRIGGER_STRATEGIES").unwrap_or_default();
        let poll_interval_ms: u64 = env::var("POLL_INTERVAL_MS").unwrap_or_else(|_| "150".into()).parse()?;
        let trigger_at_timestamp = env::var("TRIGGER_AT_TIMESTAMP")
            .ok()
            .filter(|s| !s.is_empty())
            .map(|s| s.parse::<u64>())
            .transpose()?;

        let opensea_auth = match env::var("OPENSEA_AUTH").unwrap_or_else(|_| "none".into()).to_lowercase().as_str() {
            "siwe" => OpenSeaAuthMode::Siwe,
            "cookie" => OpenSeaAuthMode::Cookie,
            _ => OpenSeaAuthMode::None,
        };
        let opensea_cookie = env::var("OPENSEA_COOKIE").ok().filter(|s| !s.is_empty());
        let proxies = csv_env("PROXIES").unwrap_or_default();

        Ok(Self {
            private_keys, rpc_urls, ws_url, chain_id,
            contract_address,
            mint_function_sig, mint_quantity, mint_price_wei, mint_calldata_override,
            priority_fee_gwei, max_fee_gwei, gas_limit,
            trigger_strategies, poll_interval_ms, trigger_at_timestamp,
            opensea_auth, opensea_cookie, proxies,
        })
    }
}

fn req_env(k: &str) -> Result<String> {
    env::var(k).map_err(|_| anyhow!("env var {} required", k))
}

fn csv_env(k: &str) -> Result<Vec<String>> {
    Ok(env::var(k)
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect())
}
