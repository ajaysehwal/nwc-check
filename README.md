<p align="center">
  <img src="desktop/public/icon.svg" alt="nwc-check icon" width="144">
</p>

# nwc-check

Conformance and safety checks for [Nostr Wallet Connect](https://github.com/nostr-protocol/nips/blob/master/47.md) (NIP-47) wallet services.

`nwc-check` connects to a wallet service the way an app would, sends it real NIP-47 requests, including malformed and adversarial ones, and reports whether it follows the spec and handles requests safely.

It has already found bugs in ZEUS, Primal, Alby Hub and the Alby JS SDK. See [docs/findings.md](docs/findings.md).

By default no check moves funds. Some create unpaid invoices in the wallet. Payment checks only run with a counterparty node and `--allow-spend`, and never on mainnet.

## Install

```sh
cargo install --git https://github.com/ajaysehwal/nwc-check
```

## Desktop app

<img src="desktop/public/icon.svg" alt="" width="64" align="right">

Prefer a window to a terminal? **NWC Check** runs the same checks:

- **Connect** by pasting a connection string. It stays in memory on your computer and is never saved.
- **Requests**: send one method, including expired, stale or unknown-client cases.
- **Checks**: run all or some, filter problems and save an HTML report.
- **Logs**: everything sent and received in the session.

Installers for macOS (`.dmg`), Windows (`.exe`) and Linux (`.deb`, `.AppImage`) will be on the [Releases](https://github.com/ajaysehwal/nwc-check/releases) page once the first one is published. They aren't signed with a paid developer certificate, so your system warns you the first time:

- **macOS:** open the app once, then go to System Settings, Privacy & Security, and choose Open Anyway.
- **Windows:** choose More info, then Run anyway.

Each release lists SHA-256 checksums. To build it yourself instead (needs Rust and Node.js):

```sh
cd desktop
npm install
npm run tauri dev     # run it
npm run tauri build   # make the .app and .dmg
```

Spending is off by default and refused on mainnet. Use a test connection. More in [docs/desktop.md](docs/desktop.md).

## Command line

```sh
nwc-check run "nostr+walletconnect://<wallet-pubkey>?relay=wss://...&secret=..."
```

The connection string contains a secret. To keep it out of your shell history, pass it through `NWC_URI` instead:

```sh
export NWC_URI="nostr+walletconnect://..."
nwc-check run
```

| Option | Description |
|---|---|
| `--readonly-uri <URI>` | Second connection without `pay_invoice`, for SAFE-05 (or `NWC_READONLY_URI`) |
| `--output <PATH>`, `-o` | Write the report to this file. Defaults to `nwc-check-report.html` for `html`, and to stdout for `json` and `junit` |
| `--config <PATH>` | Settings file (default `./nwc-check.toml` when it exists) |
| `--network <NETWORK>` | Fail if the wallet reports a different network (`mainnet`, `testnet`, `signet`, `regtest`) |
| `--only <IDS>` | Only run checks whose ID starts with one of these prefixes, e.g. `DISC,ENC-01` |
| `--skip <IDS>` | Leave out checks whose ID starts with one of these prefixes, e.g. `SAFE-02,SAFE-08` |
| `--format <FORMAT>` | `text` (default), `json`, `html` or `junit` |
| `--timeout <SECS>` | Seconds to wait for each reply (default 10) |
| `--strict` | Treat warnings as failures |
| `--no-color` | Disable colored output (`NO_COLOR` is also respected) |

`nwc-check list` prints all checks. With `--only` and `--skip`, checks that aren't selected send nothing and move no funds, so `nwc-check run --only ENC-03` takes seconds. Checks that share a request run it once: `--only PAY-03` sends the one payment PAY-02, PAY-03 and CORE-07 use, and reports only PAY-03. An ID prefix that matches no check is an error.

To share a run, also write it as a single HTML page:

```sh
nwc-check run --format html "nostr+walletconnect://..."
```

The run shows its usual progress and results, writes `nwc-check-report.html` (or the file given with `--output`), and ends with a `file://` link to open it. The page has no scripts and loads nothing from the network. It shows the verdict, each problem with its evidence and a link to the spec, and every result grouped by section.

For CI, `--format junit` writes JUnit XML, to stdout or to the file given with `--output`, with one test suite per section and one test case per check. Failures carry the reason, the spec link and the requests. Skips are marked as skipped. Warnings fail only with `--strict`, matching the exit code.

### Send one request

`nwc-check request` sends a single NIP-47 request and prints the request and reply events, the encryption both ways, the time it took and the decrypted reply. It's the quickest way to look at one method by hand, or to confirm a bug before reporting it.

```sh
export NWC_URI="nostr+walletconnect://..."
nwc-check request get_info
nwc-check request make_invoice --params '{"amount":21000,"description":"test"}'
nwc-check request get_info --encryption nip04
nwc-check request get_info --encryption nwc_check_unsupported   # as ENC-03 does
nwc-check request get_info --expired                            # as SAFE-01 does
nwc-check request get_info --unknown-client                     # as ERR-02 does
nwc-check request lookup_invoice --params '{"payment_hash":"..."}' --json | jq .result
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

Spending methods follow the same rules as `run`: they need `--allow-spend`, they're refused unless the wallet reports a network other than mainnet, and they can't pay more than `--max-sats`. The amount is read from the invoice or the params before anything is sent. The exit code is 0 for a result, 1 for an error reply, and 2 when there's no reply or the input is invalid.

### Settings file

Instead of passing options every time, keep them in `nwc-check.toml`:

```sh
nwc-check init                # write nwc-check.toml with every setting commented
nwc-check init --polar alice  # fill in the counterparty from an LND node in Polar
nwc-check run "nostr+walletconnect://..."
```

`run` reads `./nwc-check.toml` when it exists, or the file given by `--config` (or `NWC_CHECK_CONFIG`). Options on the command line override the file. The connection string is never stored in it.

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

### Payment checks

Payment checks need a second node you control, the counterparty. It pays an invoice from `make_invoice` and creates an invoice for the wallet to pay with `pay_invoice`. Only LND is supported for now.

```sh
nwc-check run --allow-spend \
  --lnd-url https://localhost:8080 \
  --lnd-macaroon ~/.lnd/data/chain/bitcoin/regtest/admin.macaroon \
  --lnd-cert ~/.lnd/tls.cert
```

The counterparty needs a route to the wallet, for example a channel on regtest or signet.

Spending is guarded:

- Without `--allow-spend`, no request that can move funds is sent, and the counterparty isn't contacted.
- If the wallet or the counterparty is on mainnet, or they're on different networks, payment checks are skipped. There is no override.
- Each payment is 10 sats by default (`--amount`), and all payments in a run together never move more than `--max-sats` (default 100). A payment that would go over is skipped.

| Option | Description |
|---|---|
| `--lnd-url <URL>` | LND REST URL |
| `--lnd-macaroon <PATH>` | Macaroon with info:read, invoices:write and offchain:write, e.g. `admin.macaroon` |
| `--lnd-cert <PATH>` | TLS certificate, for nodes with a self-signed cert |
| `--allow-spend` | Allow checks that move funds |
| `--amount <SATS>` | Amount of each test payment (default 10) |
| `--max-sats <SATS>` | Most sats a run may move in total (default 100) |
| `--budget-sats <SATS>` | Remaining budget of the connection, for wallets without `get_budget` |

### Output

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

### Try it without a wallet

The repository includes a mock wallet service that runs on a local relay and prints its connection string:

```sh
cargo run --example mock_wallet            # a wallet that behaves correctly
cargo run --example mock_wallet -- --buggy # a wallet with deliberate bugs
```

Then pass the printed connection string to `nwc-check run` in another terminal.

### Exit codes

| Code | Meaning |
|---|---|
| 0 | No failures |
| 1 | At least one check failed, or a warning with `--strict` |
| 2 | Invalid input or the wallet could not be reached |

## Checks

The checks are grouped in ten sections, from discovery and encryption to payments and budget safety. Each has a severity (`CRITICAL` to `LOW`) that says what to fix first, and a level: `MUST` and `SAFETY` problems fail the run, `SHOULD` problems warn.

See [docs/checks.md](docs/checks.md) for every check, what it sends and when it skips, or run `nwc-check list`.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for how the code is laid out, how to add a check and how to run the tests.

## License

MIT
