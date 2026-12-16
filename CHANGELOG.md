# Changelog

## Unreleased

- The project is now NWC Lab, formerly nwc-check. The command is `nwc-lab`, and `nwc-check.toml`
  still works. The desktop app installs separately, so remove "NWC Check" yourself.
- Payment checks can pay a Lightning address instead of using an LND node:
  `--counterparty-address name@domain`, or in the desktop app.
- Desktop app: a simpler Checks screen, with results grouped in collapsible sections.
- Desktop app: sending a payment from Requests needs no tick or sats limit on test networks, and
  one tick on mainnet.

## 0.2.0

- Desktop app: an Advanced screen that sends up to 1000 read-only requests to test rate limiting,
  and measures response times.
- SAFE-15: a burst of requests must be rate limited and the wallet must recover. Off by default;
  turn it on with `--with-flood` or in the app's check options.
- Payments on mainnet are now possible with a second opt-in: `--allow-mainnet`, or a confirmation
  in the desktop app. They were always refused before. Safety checks try to make the wallet pay
  twice or over budget, so a wallet with that bug can lose more than the limit.
- SAFE-07 is removed: it tested `create_connection`, Alby Hub's own method.

## 0.1.0

First release.

- `nwc-check run`: spec and safety checks for NIP-47 wallet services, with text, JSON, HTML and
  JUnit reports. Run a subset with `--only` and `--skip`.
- Payment checks through an LND node you control. Spending is off by default, limited in sats and
  never happens on mainnet.
- `nwc-check request`: send one request, including expired, stale and unknown-client cases.
- `nwc-check init`: write a settings file, or fill it in from a Polar node.
- NWC Check desktop app for macOS, Windows and Linux. The installers aren't signed with a paid
  developer certificate.
