<p align="center">
  <img src="desktop/public/icon.svg" alt="" width="128">
</p>

<h1 align="center">NWC Lab</h1>

<p align="center">
  Test lab for <a href="https://github.com/nostr-protocol/nips/blob/master/47.md">Nostr Wallet Connect</a> wallet services: spec checks, safety tests and load tests.<br>
  Use the desktop app or the command line.
</p>

`nwc-lab` talks to your wallet service the way an app would, including with malformed and adversarial requests, and tells you what breaks. It has already [found bugs](docs/findings.md) in ZEUS, Primal, Alby Hub and the Alby JS SDK.

## Desktop app

1. Download the installer for your system from [Releases](https://github.com/ajaysehwal/nwc-lab/releases): `.dmg` (macOS), `.exe` (Windows), `.deb` or `.AppImage` (Linux).
2. Open it and paste your wallet's connection string.
3. Run the checks, or send single requests.

The installers aren't signed with a paid certificate, so you get a warning the first time. On macOS, open the app once, then choose **Open Anyway** in System Settings, Privacy & Security. On Windows, choose **More info**, then **Run anyway**.

More in [docs/desktop.md](docs/desktop.md).

## Command line

Install (needs [Rust](https://rustup.rs)):

```sh
cargo install --git https://github.com/ajaysehwal/nwc-lab --tag v0.3.0 nwc-lab
```

Run the checks. Passing the connection string through `NWC_URI` keeps its secret out of your shell history if you load it from a file or password manager:

```sh
export NWC_URI="nostr+walletconnect://..."
nwc-lab run
```

| Command | What it does |
|---|---|
| `nwc-lab run` | Run the checks |
| `nwc-lab run --only DISC,ENC` | Run only some of them |
| `nwc-lab run --format html` | Also write a report to share |
| `nwc-lab request get_info` | Send one request and see the reply |
| `nwc-lab list` | List all checks |

All options, settings files, payment checks and CI output are in [docs/cli.md](docs/cli.md).

## Is it safe?

- Checks never move funds unless you turn payments on. In the app, a payment you send yourself goes through on test networks.
- Real bitcoin on mainnet always needs its own opt-in.
- Some checks create unpaid invoices in the wallet.
- The connection string is a spending key. Use a test connection with a small budget, and delete it afterwards.

## Learn more

| | |
|---|---|
| [Checks](docs/checks.md) | Every check, what it sends and when it skips |
| [Command line](docs/cli.md) | All options |
| [Desktop app](docs/desktop.md) | Screens, security and building it yourself |
| [Findings](docs/findings.md) | Bugs found in real wallets |
| [Changelog](CHANGELOG.md) | What's in each release |
| [Contributing](CONTRIBUTING.md) | Code layout, adding a check, tests |

## License

MIT
