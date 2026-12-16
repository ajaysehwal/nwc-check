# NWC Check desktop app

A window over the same library the CLI uses, built with [Tauri](https://tauri.app).

## Run it

Needs Rust, Node.js and, on macOS, the Xcode command line tools.

```sh
cd desktop
npm install
npm run tauri dev     # while developing
npm run tauri build   # .app and .dmg in src-tauri/target/release/bundle
```

No wallet at hand? `cargo run --example mock_wallet` in the repository root prints a connection
string for a local one (`-- --buggy` makes checks fail).

## Release

Add the version to `CHANGELOG.md`, then push a tag named `v<version>`, matching the versions in
`Cargo.toml` and `desktop/src-tauri/tauri.conf.json`. CI
builds the installers and creates a draft release; check them, then publish it.

## Screens

| Screen | What it does |
|---|---|
| Connect | One hidden input for the connection string, with progress and Cancel |
| Overview | Network, methods, encryption, relays and the get_info reply |
| Requests | Pick a method, edit params, add edge cases, read the decrypted reply |
| Checks | Pick who the wallet pays (nobody, a Lightning address or an LND node), run all or selected checks, and save an HTML report |
| Advanced | Rate limit burst and response time, with read-only methods only |
| Logs | Everything sent and received in this session |

## Keeping the connection string safe

- It goes from the input to Rust once; the input is cleared and Rust never sends it back.
- It is held in memory only. Nothing is written to disk except a report you ask to save.
- Everything returned to the page, including reports, has connection secrets removed.
- The page has a strict content security policy, loads nothing remote, renders wallet data as
  text only, and may call nothing but the app's own commands.
- A payment you send from Requests goes through on test networks. On mainnet, or when the wallet
  doesn't report its network, you have to allow it every time. There's no sats limit there.
- Payment checks are off by default and limited in sats per run. Mainnet needs its own tick.

This lowers risk; it can't remove it. Software on your computer that reads the clipboard or
memory can still get the string, and the network is what the wallet reports. Use a test
connection with a small budget, and delete it afterwards.

## Icon

`public/icon.svg` is the Nostr Wallet Connect logo from [nwc.dev](https://nwc.dev) with a lab
flask. After changing it, run `npm run tauri icon -- public/icon.svg` and remove the mobile and
Windows Store images it adds.

## Layout

```
desktop/
├── src/              TypeScript UI, no framework
│   ├── api.ts        the only calls into Rust
│   ├── dom.ts        element helpers (text only, never HTML)
│   └── views/        one file per screen
└── src-tauri/src/
    ├── lib.rs        Tauri commands
    ├── session.rs    the connected wallet, testable without a window
    └── redact.rs     removes secrets from everything sent to the page
```

The app is its own Cargo workspace, so installing the CLI never builds Tauri.
