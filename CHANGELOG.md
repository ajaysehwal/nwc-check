# Changelog

## Unreleased

- Payments on mainnet are possible with a second opt-in: `--allow-mainnet`, or a confirmation
  in the desktop app. They were refused before.
- SAFE-07 is removed: it tested `create_connection`, Alby Hub's own method.
- SAFE-15: a burst of requests must be rate limited and the wallet must recover. Off by default;
  turn it on with `--with-flood`.
- Desktop app: an Advanced screen with a rate limit test and response times.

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
