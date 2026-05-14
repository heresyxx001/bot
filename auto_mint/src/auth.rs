// SIWE authentication for OpenSea — kept verbatim from the original module
// (used by the eligibility module when OPENSEA_AUTH=siwe).

use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use ethers::signers::{LocalWallet, Signer};
use reqwest::{cookie::Jar, Client};
use serde::Deserialize;
use std::sync::Arc;

const SIWE_DOMAIN: &str = "opensea.io";
const SIWE_URI: &str = "https://opensea.io/";
const SIWE_STATEMENT: &str =
    "Click to sign in and accept the OpenSea Terms of Service (https://opensea.io/tos) and Privacy Policy (https://opensea.io/privacy).";
const SIWE_VERSION: &str = "1";

const NONCE_URL: &str = "https://opensea.io/__api/auth/siwe/nonce";
const VERIFY_URL: &str = "https://opensea.io/__api/auth/siwe/verify";

#[allow(dead_code)]
#[derive(Debug, Deserialize)]
struct NonceResponse {
    nonce: String,
}

pub struct SiweAuth {
    client: Client,
    wallet: LocalWallet,
}

impl SiweAuth {
    pub fn new(private_key: &str, proxies: Option<&[String]>) -> Result<Self> {
        let wallet: LocalWallet = private_key.parse()
            .context("Failed to parse private key as LocalWallet")?;
        let jar = Arc::new(Jar::default());
        let mut builder = Client::builder()
            .cookie_provider(jar)
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36");

        if let Some(list) = proxies {
            if !list.is_empty() {
                let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
                let p = &list[nanos as usize % list.len()];
                builder = builder.proxy(reqwest::Proxy::all(p)?);
            }
        }
        Ok(Self { client: builder.build()?, wallet })
    }

    pub fn build_client_from_cookies(cookie_string: &str, proxies: Option<&[String]>) -> Result<Client> {
        let jar = Arc::new(Jar::default());
        let url = "https://opensea.io".parse::<reqwest::Url>()
            .map_err(|e| anyhow!("Invalid URL: {}", e))?;
        for cookie in cookie_string.split(';') {
            let c = cookie.trim();
            if !c.is_empty() { jar.add_cookie_str(c, &url); }
        }
        let mut builder = Client::builder()
            .cookie_provider(jar)
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36");
        if let Some(list) = proxies {
            if !list.is_empty() {
                let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
                let p = &list[nanos as usize % list.len()];
                builder = builder.proxy(reqwest::Proxy::all(p)?);
            }
        }
        Ok(builder.build()?)
    }

    pub async fn authenticate(&self, chain_id: u64) -> Result<Client> {
        let nonce = self.get_nonce().await?;
        let issued_at = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let address = format!("{:?}", self.wallet.address()).to_lowercase();
        let chain_id_str = chain_id.to_string();
        let message_text = self.create_siwe_message(&address, &nonce, &issued_at, chain_id);

        let signature = self.wallet.sign_message(&message_text).await?;
        let signature_hex = format!("0x{}", hex::encode(signature.to_vec()));
        let recovered = signature.recover(message_text.as_bytes())?;
        if recovered != self.wallet.address() {
            return Err(anyhow!("recovered {:?} != wallet {:?}", recovered, self.wallet.address()));
        }
        self.verify_signature(&address, &nonce, &issued_at, &chain_id_str, &signature_hex).await?;
        Ok(self.client.clone())
    }

    async fn get_nonce(&self) -> Result<String> {
        let response = self.client.post(NONCE_URL)
            .header("content-type", "application/json")
            .header("content-length", "0")
            .header("origin", "https://opensea.io")
            .header("referer", "https://opensea.io/")
            .send().await?;
        if !response.status().is_success() {
            return Err(anyhow!("Failed to get nonce: {}", response.status()));
        }
        let body = response.text().await?;
        if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&body) {
            if let Some(n) = parsed["nonce"].as_str() { return Ok(n.to_string()); }
            if let Some(n) = parsed["data"]["nonce"].as_str() { return Ok(n.to_string()); }
        }
        let nonce = body.trim().to_string();
        if nonce.is_empty() { return Err(anyhow!("Nonce response was empty")); }
        Ok(nonce)
    }

    fn create_siwe_message(&self, address: &str, nonce: &str, issued_at: &str, chain_id: u64) -> String {
        format!(
            "{domain} wants you to sign in with your account:\n{address}\n\n{statement}\n\nURI: {uri}\nVersion: {version}\nChain ID: {chain_id}\nNonce: {nonce}\nIssued At: {issued_at}",
            domain = SIWE_DOMAIN, address = address, statement = SIWE_STATEMENT,
            uri = SIWE_URI, version = SIWE_VERSION, chain_id = chain_id, nonce = nonce, issued_at = issued_at
        )
    }

    async fn verify_signature(&self, address: &str, nonce: &str, issued_at: &str, chain_id: &str, signature: &str) -> Result<()> {
        let body = serde_json::json!({
            "message": {
                "domain": SIWE_DOMAIN, "address": address, "statement": SIWE_STATEMENT,
                "uri": SIWE_URI, "version": SIWE_VERSION, "chainId": chain_id,
                "nonce": nonce, "issuedAt": issued_at,
            },
            "signature": signature, "chainArch": "EVM", "connectorId": "io.metamask",
        });
        let resp = self.client.post(VERIFY_URL)
            .header("content-type", "application/json")
            .header("origin", "https://opensea.io")
            .header("referer", "https://opensea.io/")
            .body(body.to_string())
            .send().await?;
        if !resp.status().is_success() {
            let s = resp.status();
            let b = resp.text().await.unwrap_or_default();
            return Err(anyhow!("Failed to verify SIWE: {} — {}", s, b));
        }
        Ok(())
    }

    #[allow(dead_code)]
    pub fn get_client(&self) -> Client { self.client.clone() }
}
