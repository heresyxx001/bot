# auto_mint

Low-latency, multi-wallet auto-mint bot in Rust. Built on top of the existing
`SiweAuth` module from this repo, which handles OpenSea SIWE authentication for
eligibility lookups.

## Architecture

```
main.rs  ── orchestrator
 ├─ config.rs       env loader
 ├─ wallet_pool.rs  parses N private keys, picks fastest RPC, prefetches nonces
 ├─ auth.rs         OpenSea SIWE (verbatim from original module)
 ├─ eligibility.rs  per-wallet eligibility (OpenSea API + on-chain fallback)
 ├─ detector.rs     polls trigger strategies (paused/saleStartTime/SeaDrop/...)
 └─ minter.rs       pre-signs all txs, broadcasts to all RPCs concurrently
```

## How latency is minimised

1. **Prefetch + cache.** Nonce, chain id, and gas template fetched once at startup.
2. **Pre-sign.** Every wallet's mint tx is RLP-encoded + signed *before* the
   trigger fires. Hot path is just `eth_sendRawTransaction`.
3. **RPC race.** The same raw tx is broadcast to every configured RPC in
   parallel via `futures::join_all`; first confirmation wins, the rest are
   ignored (`already known` / `nonce too low` are treated as benign).
4. **Wallet fan-out.** All wallets dispatch in parallel via `tokio::spawn`,
   no serial waits.
5. **Tight poll loop.** Trigger detector polls every `POLL_INTERVAL_MS` (default
   150ms) across multiple strategies in parallel.

## Configuration

Copy `.env.example` to `.env` and fill in:

| Var | Required | Notes |
|---|---|---|
| `WALLET_PRIVATE_KEYS` | yes | Comma-separated 0x-prefixed keys |
| `RPC_URLS` | yes | Comma-separated; more = faster fan-out |
| `CHAIN_ID` | yes | 1=Ethereum, 8453=Base, etc. |
| `CONTRACT_ADDRESS` | yes | Target NFT contract |
| `MINT_FUNCTION_SIG` | yes | e.g. `mintPublic(uint256)` |
| `MINT_QUANTITY` | yes | Per wallet, capped by eligibility |
| `MINT_PRICE_WEI` | yes | Per token; total = price * qty |
| `MINT_CALLDATA_OVERRIDE` | no | Hex; bypasses sig builder for custom mints |
| `PRIORITY_FEE_GWEI` / `MAX_FEE_GWEI` / `GAS_LIMIT` | yes | EIP-1559 |
| `TRIGGER_STRATEGIES` | yes | `paused,sale_start_time,is_active,sea_drop_public,os_api` |
| `POLL_INTERVAL_MS` | yes | Default 150 |
| `TRIGGER_AT_TIMESTAMP` | no | Unix seconds; fires at this time regardless |
| `OPENSEA_AUTH` | yes | `siwe` / `cookie` / `none` |
| `OPENSEA_COOKIE` | when cookie | Full cookie string from DevTools |

## Run

```bash
cd auto_mint
cargo build --release
RUST_LOG=info ./target/release/auto_mint
```

## Adding a new mint function shape

Either:
- add a branch in `eligibility::build_calldata`, or
- compute the calldata externally and set `MINT_CALLDATA_OVERRIDE=0x...`.

## Trigger strategy reference

| Strategy | What it calls | Fires when |
|---|---|---|
| `paused` | `paused()` returns bool | bool is `false` |
| `is_active` | `isActive()` then `mintActive()` | either returns `true` |
| `sale_start_time` | `saleStartTime()` | non-zero AND `<= block.timestamp` |
| `sea_drop_public` | `ISeaDrop(0x00005EA0...).getPublicDrop(contract)` | startTime <= now < endTime |
| `os_api` | (placeholder) | currently a no-op; wire up when you know the endpoint |

You can list multiple strategies; the first to evaluate true wins.

## Disclaimer

Use only with contracts you own or have legitimate access to. Automating
OpenSea's web endpoints may violate their ToS — keep `OPENSEA_AUTH=none` if you
want a pure on-chain bot.
