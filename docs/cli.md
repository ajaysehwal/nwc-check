# Command line

Every `nwc-lab` command and option. For a first run, see the [README](../README.md#command-line).

## Run the checks

```sh
nwc-lab run "nostr+walletconnect://<wallet-pubkey>?relay=wss://...&secret=..."
```

The connection string contains a secret. To keep it out of your shell history, pass it through `NWC_URI` instead:

```sh
export NWC_URI="nostr+walletconnect://..."
nwc-lab run
```

| Option | Description |
|---|---|
| `--readonly-uri <URI>` | Second connection without `pay_invoice`, for SAFE-05 (or `NWC_READONLY_URI`) |
| `--output <PATH>`, `-o` | Write the report to this file. Defaults to `nwc-lab-report.html` for `html`, and to stdout for `json` and `junit` |
| `--config <PATH>` | Settings file (default `./nwc-lab.toml` when it exists) |
| `--network <NETWORK>` | Fail if the wallet reports a different network (`mainnet`, `testnet`, `signet`, `regtest`) |
| `--only <IDS>` | Only run checks whose ID starts with one of these prefixes, e.g. `DISC,ENC-01` |
| `--skip <IDS>` | Leave out checks whose ID starts with one of these prefixes, e.g. `SAFE-02,SAFE-08` |
| `--format <FORMAT>` | `text` (default), `json`, `html` or `junit` |
| `--timeout <SECS>` | Seconds to wait for each reply (default 10) |
| `--strict` | Treat warnings as failures |
| `--with-flood` | Run SAFE-15, which sends a burst of 60 `get_info` requests to test rate limiting |
| `--no-color` | Disable colored output (`NO_COLOR` is also respected) |

`nwc-lab list` prints all checks. With `--only` and `--skip`, checks that aren't selected send nothing and move no funds, so `nwc-lab run --only ENC-03` takes seconds. Checks that share a request run it once: `--only PAY-03` sends the one payment PAY-02, PAY-03 and CORE-07 use, and reports only PAY-03. An ID prefix that matches no check is an error.

To share a run, also write it as a single HTML page:

```sh
nwc-lab run --format html "nostr+walletconnect://..."
```

The run shows its usual progress and results, writes `nwc-lab-report.html` (or the file given with `--output`), and ends with a `file://` link to open it. The page has no scripts and loads nothing from the network. It shows the verdict, each problem with its evidence and a link to the spec, and every result grouped by section.

For CI, `--format junit` writes JUnit XML, to stdout or to the file given with `--output`, with one test suite per section and one test case per check. Failures carry the reason, the spec link and the requests. Skips are marked as skipped. Warnings fail only with `--strict`, matching the exit code.

## Send one request

`nwc-lab request` sends a single NIP-47 request and prints the request and reply events, the encryption both ways, the time it took and the decrypted reply. It's the quickest way to look at one method by hand, or to confirm a bug before reporting it.

```sh
export NWC_URI="nostr+walletconnect://..."
nwc-lab request get_info
nwc-lab request make_invoice --params '{"amount":21000,"description":"test"}'
nwc-lab request get_info --encryption nip04
nwc-lab request get_info --encryption nwc_lab_unsupported   # as ENC-03 does
nwc-lab request get_info --expired                            # as SAFE-01 does
nwc-lab request get_info --unknown-client                     # as ERR-02 does
nwc-lab request lookup_invoice --params '{"payment_hash":"..."}' --json | jq .result
```

| Option | Description |
|---|---|
| `--params <JSON>`, `-p` | Request params |
| `--encryption <SCHEME>` | `nip44_v2`, `nip04`, `none`, or any other value to test an unsupported scheme. Defaults to `nip44_v2` when the wallet advertises it |
| `--expired` | Add an `expiration` tag that passed a minute ago |
| `--stale` | Sign the request as if it was made an hour ago |
| `--unknown-client` | Sign with a new key the wallet doesn't know |
| `--allow-spend` | Allow `pay_invoice`, `pay_keysend` and the `multi_pay` methods |
| `--max-sats <SATS>` | Most the request may pay (default 100) |
| `--json` | Print only the reply's JSON |

Spending methods follow the same rules as `run`: they need `--allow-spend`, they need `--allow-mainnet` too on mainnet or when the wallet doesn't report its network, and they can't pay more than `--max-sats`. The amount is read from the invoice or the params before anything is sent. The exit code is 0 for a result, 1 for an error reply, and 2 when there's no reply or the input is invalid.

## Settings file

Instead of passing options every time, keep them in `nwc-lab.toml`:

```sh
nwc-lab init                # write nwc-lab.toml with every setting commented
nwc-lab init --polar alice  # fill in the counterparty from an LND node in Polar
nwc-lab run "nostr+walletconnect://..."
```

`run` reads `./nwc-lab.toml` when it exists, or the file given by `--config` (or `NWC_LAB_CONFIG`). Options on the command line override the file. The connection string is never stored in it. `nwc-check.toml` and `NWC_CHECK_CONFIG`, from before the rename, still work.

```toml
timeout = 10
network = "regtest"
strict = false

[lnd]
url = "https://127.0.0.1:8082"
macaroon = "~/.polar/networks/1/volumes/lnd/alice/data/chain/bitcoin/regtest/admin.macaroon"
cert = "~/.polar/networks/1/volumes/lnd/alice/tls.cert"

[spending]
allow = true
amount = 10
max_sats = 100
```

Paths can be relative to the file or start with `~/`. Unknown keys are rejected, so a typo doesn't silently fall back to a default.

## Payment checks

Payment checks need a second node you control, the counterparty. It pays an invoice from `make_invoice` and creates an invoice for the wallet to pay with `pay_invoice`. It can be an LND node, or a Lightning address.

```sh
nwc-lab run --allow-spend \
  --lnd-url https://localhost:8080 \
  --lnd-macaroon ~/.lnd/data/chain/bitcoin/regtest/admin.macaroon \
  --lnd-cert ~/.lnd/tls.cert
```

### Paying a Lightning address

Without a second node, give an address you own and the wallet pays it:

```sh
nwc-lab run --allow-spend --counterparty-address name@example.com
```

Invoices come from LNURL-pay, and payments are confirmed with the LUD-21 `verify` URL when the service has one. An address can't pay the wallet, so the receive checks are skipped; see [checks.md](checks.md#lightning-address-counterparty). On mainnet this also needs `--allow-mainnet`, and the sats go to whoever owns the address. In the settings file it's `[lightning_address] address`.

To try it on regtest, serve a Lightning address backed by one of your LND nodes. Invoices come from that node, so the wallet under test needs a route to it:

```sh
cargo run --example lnurl_server -- \
  --lnd-url https://127.0.0.1:8085 \
  --lnd-macaroon ~/.polar/networks/1/volumes/lnd/erin/data/chain/bitcoin/regtest/admin.macaroon \
  --lnd-cert ~/.polar/networks/1/volumes/lnd/erin/tls.cert
# prints bob@127.0.0.1:3000

nwc-lab run --allow-spend --counterparty-address bob@127.0.0.1:3000 "nostr+walletconnect://..."
```

Add `--no-verify` to serve the address without LUD-21 `verify` URLs, like services that don't support it.

The counterparty needs a route to the wallet, for example a channel on regtest or signet.

Spending is guarded:

- Without `--allow-spend`, no request that can move funds is sent, and the counterparty isn't contacted.
- If the wallet or the counterparty is on mainnet, payment checks are skipped unless you add `--allow-mainnet`. That spends real bitcoin, so it can't be set in the settings file.
- If they're on different networks, payment checks are skipped.
- `--max-sats` limits what nwc-lab asks to pay. The safety checks try to make the wallet pay twice or over budget, so a wallet with that bug can lose more.
- Each payment is 10 sats by default (`--amount`), and all payments in a run together never move more than `--max-sats` (default 100). A payment that would go over is skipped.

| Option | Description |
|---|---|
| `--counterparty-address <NAME@DOMAIN>` | Pay a Lightning address instead of using an LND node |
| `--lnd-url <URL>` | LND REST URL |
| `--lnd-macaroon <PATH>` | Macaroon with info:read, invoices:write and offchain:write, e.g. `admin.macaroon` |
| `--lnd-cert <PATH>` | TLS certificate, for nodes with a self-signed cert |
| `--allow-spend` | Allow checks that move funds |
| `--allow-mainnet` | Also run them on mainnet, with real bitcoin |
| `--amount <SATS>` | Amount of each test payment (default 10) |
| `--max-sats <SATS>` | Most sats a run may move in total (default 100) |
| `--budget-sats <SATS>` | Remaining budget of the connection, for wallets without `get_budget` |

## Output

Progress is shown live while the checks run. Each section is printed as soon as it completes, and every problem is explained at the end:

```
Responses
  ✔ RESP-01  result_type matches the method                     get_info
  ⚠ RESP-04  Reply references the request and client            no p tag for the client

Problems found (1)

  ⚠ RESP-04 Reply references the request and client  SHOULD
    Found  no p tag for the client
    Why    Without e and p tags, clients can't match replies to their requests.

⚠ Passed with warnings  15 passed · 1 warning · 0 failed · 3 skipped  (42 ms)
```

## Try it without a wallet

The repository includes a mock wallet service that runs on a local relay and prints its connection string:

```sh
cargo run --example mock_wallet            # a wallet that behaves correctly
cargo run --example mock_wallet -- --buggy # a wallet with deliberate bugs
```

Then pass the printed connection string to `nwc-lab run` in another terminal.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | No failures |
| 1 | At least one check failed, or a warning with `--strict` |
| 2 | Invalid input or the wallet could not be reached |
