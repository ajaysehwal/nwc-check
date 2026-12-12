//! One NIP-47 request with every edge case the checks use, behind the same spending guard for
//! the CLI and the desktop app.

use std::str::FromStr;
use std::time::Instant;

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use lightning_invoice::{Bolt11Invoice, Currency};
use nostr_sdk::prelude::{Event, Keys, Timestamp};
use serde_json::Value;

use crate::wallet::{Encryption, Reply, Request, Scheme, Wallet, WalletError};

pub const SPENDING: [&str; 4] =
	["pay_invoice", "pay_keysend", "multi_pay_invoice", "multi_pay_keysend"];

#[derive(Clone, Debug)]
pub struct Options {
	pub method: String,
	pub params: Value,
	/// None picks nip44_v2 when the wallet advertises it. "none", "nip04", "nip44_v2", or any
	/// other value to test an unsupported scheme.
	pub encryption: Option<&'static str>,
	pub expired: bool,
	pub stale: bool,
	pub unknown_client: bool,
	pub allow_spend: bool,
	/// Lets a spending request go to mainnet, or to a wallet that doesn't report its network.
	pub allow_mainnet: bool,
	pub max_sats: u64,
}

pub struct Sent {
	pub event: Event,
	pub reply: Result<Reply, WalletError>,
	pub ms: u128,
	/// Set when the request could spend: the network and the most it can pay.
	pub spent_on: Option<(String, u64)>,
}

impl Sent {
	pub fn encryption(&self) -> &str {
		self.event
			.tags
			.iter()
			.find(|tag| tag.kind() == "encryption")
			.and_then(|tag| tag.content())
			.unwrap_or("none (NIP-04)")
	}
}

impl Options {
	/// The most the request can pay in msats, or None when it can't spend. Fails when spending
	/// isn't allowed or goes over the limit, so call it before connecting.
	pub fn spend_limit(&self) -> Result<Option<u64>> {
		if !SPENDING.contains(&self.method.as_str()) {
			return Ok(None);
		}
		ensure!(self.allow_spend, "{} can move funds and spending is off", self.method);
		let msat = spend_msat(&self.method, &self.params, self.allow_mainnet)?;
		ensure!(
			msat <= self.max_sats.saturating_mul(1000),
			"this pays {} sats, more than the limit of {}",
			msat.div_ceil(1000),
			self.max_sats
		);
		Ok(Some(msat))
	}
}

pub async fn send(wallet: &Wallet, options: &Options) -> Result<Sent> {
	let spend_msat = options.spend_limit()?;
	let info = wallet.info_event().await.context("failed to read the wallet's info event")?;
	let advertises_nip44 = info
		.as_ref()
		.and_then(|event| event.tags.iter().find(|tag| tag.kind() == "encryption"))
		.and_then(|tag| tag.content())
		.is_some_and(|schemes| schemes.split_whitespace().any(|s| s == Scheme::Nip44.as_str()));
	let encryption = match options.encryption {
		None if advertises_nip44 => Encryption::Tagged(Scheme::Nip44),
		None | Some("none") => Encryption::Untagged,
		Some("nip44_v2") => Encryption::Tagged(Scheme::Nip44),
		Some("nip04") => Encryption::Tagged(Scheme::Nip04),
		Some(other) => Encryption::Unsupported(other),
	};

	let spent_on = match spend_msat {
		Some(msat) => {
			let network = wallet
				.send(Request::new("get_info", encryption))
				.await
				.ok()
				.and_then(|reply| reply.result()?.get("network")?.as_str().map(str::to_owned));
			match network {
				Some(network) if network != "mainnet" => Some((network, msat)),
				network if options.allow_mainnet => {
					Some((network.unwrap_or_else(|| "an unknown network".to_owned()), msat))
				}
				Some(_) => bail!("the wallet is on mainnet; paying there needs the mainnet opt-in"),
				None => bail!(
					"the wallet didn't report its network, so paying needs the mainnet opt-in"
				),
			}
		}
		None => None,
	};

	let mut request = Request::new(&options.method, encryption).params(options.params.clone());
	let ago = |secs| Timestamp::from_secs(Timestamp::now().as_secs() - secs);
	if options.expired {
		request = request.expiration(ago(60));
	}
	if options.stale {
		request = request.created_at(ago(60 * 60));
	}
	if options.unknown_client {
		request = request.signer(Keys::generate());
	}
	let signed = wallet.sign(request).map_err(|error| anyhow!("{error}"))?;
	let started = Instant::now();
	let reply = wallet.deliver(&signed).await;
	Ok(Sent { event: signed.event().clone(), reply, ms: started.elapsed().as_millis(), spent_on })
}

/// The most a spending request can pay. A wallet may use either the invoice's amount or the
/// amount param, so the larger one counts.
fn spend_msat(method: &str, params: &Value, allow_mainnet: bool) -> Result<u64> {
	let amount = |value: &Value| value.get("amount").and_then(Value::as_u64);
	let invoice = |value: &Value| -> Result<u64> {
		let decoded = value
			.get("invoice")
			.and_then(Value::as_str)
			.map(Bolt11Invoice::from_str)
			.context("no invoice in params")?
			.map_err(|error| anyhow!("invalid invoice: {error}"))?;
		ensure!(
			allow_mainnet || decoded.currency() != Currency::Bitcoin,
			"this is a mainnet invoice; paying it needs the mainnet opt-in"
		);
		amount(value)
			.max(decoded.amount_milli_satoshis())
			.context("the invoice has no amount; set amount in params")
	};
	let keysend = |value: &Value| amount(value).context("keysend params need an amount in msats");
	let each = |key: &str, one: &dyn Fn(&Value) -> Result<u64>| -> Result<u64> {
		let items = params
			.get(key)
			.and_then(Value::as_array)
			.with_context(|| format!("no {key} array in params"))?;
		items.iter().try_fold(0u64, |total, item| Ok(total.saturating_add(one(item)?)))
	};
	match method {
		"pay_invoice" => invoice(params),
		"pay_keysend" => keysend(params),
		"multi_pay_invoice" => each("invoices", &invoice),
		"multi_pay_keysend" => each("keysends", &keysend),
		_ => bail!("{method} is not a spending method"),
	}
}

#[cfg(test)]
mod tests {
	use serde_json::json;

	use super::*;

	fn options(method: &str, params: Value) -> Options {
		Options {
			method: method.to_owned(),
			params,
			encryption: None,
			expired: false,
			stale: false,
			unknown_client: false,
			allow_spend: true,
			allow_mainnet: false,
			max_sats: 100,
		}
	}

	#[test]
	fn spending_is_limited() {
		let keysends = json!({ "keysends": [{ "amount": 1000 }, { "amount": 2500 }] });
		let limit = options("multi_pay_keysend", keysends).spend_limit().unwrap();
		assert_eq!(limit, Some(3500));
		let over = options("pay_keysend", json!({ "amount": 101_000 }));
		assert!(over.spend_limit().is_err());
		let mut off = options("pay_keysend", json!({ "amount": 1000 }));
		off.allow_spend = false;
		assert!(off.spend_limit().is_err());
		assert!(options("pay_invoice", json!({ "invoice": "x" })).spend_limit().is_err());
		assert_eq!(options("get_info", json!({})).spend_limit().unwrap(), None);
	}

	#[test]
	fn mainnet_invoice_needs_the_opt_in() {
		use bitcoin::hashes::{Hash, sha256};
		use bitcoin::secp256k1::{Secp256k1, SecretKey};
		use lightning_invoice::{InvoiceBuilder, PaymentSecret};

		let key = SecretKey::from_slice(&[1; 32]).unwrap();
		let invoice = InvoiceBuilder::new(Currency::Bitcoin)
			.description("test".to_owned())
			.payment_hash(sha256::Hash::hash(&[2; 32]))
			.payment_secret(PaymentSecret([3; 32]))
			.duration_since_epoch(std::time::Duration::from_secs(1_700_000_000))
			.min_final_cltv_expiry_delta(144)
			.amount_milli_satoshis(1000)
			.build_signed(|message| Secp256k1::new().sign_ecdsa_recoverable(message, &key))
			.unwrap();
		let mut pay = options("pay_invoice", json!({ "invoice": invoice.to_string() }));
		assert!(pay.spend_limit().is_err());
		pay.allow_mainnet = true;
		assert_eq!(pay.spend_limit().unwrap(), Some(1000));
	}
}
