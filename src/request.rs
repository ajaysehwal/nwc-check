use std::str::FromStr;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use lightning_invoice::Bolt11Invoice;
use nostr::nips::nip47::NostrWalletConnectUri;
use nostr_sdk::prelude::{Keys, Timestamp};
use nwc_check::wallet::{Encryption, Reply, Request, Scheme, Wallet};
use serde_json::{Value, json};

use crate::cli::RequestArgs;

const SPENDING: [&str; 4] =
	["pay_invoice", "pay_keysend", "multi_pay_invoice", "multi_pay_keysend"];

/// What a finished request means for the exit code.
pub enum Answer {
	Result,
	Error,
}

pub async fn send(args: RequestArgs) -> Result<Answer> {
	let params: Value = match &args.params {
		Some(params) => serde_json::from_str(params).context("--params isn't valid JSON")?,
		None => json!({}),
	};
	let spends = SPENDING.contains(&args.method.as_str());
	let spend_msat = if spends {
		ensure!(args.allow_spend, "{} can move funds; pass --allow-spend", args.method);
		let msat = spend_msat(&args.method, &params)?;
		ensure!(
			msat <= args.max_sats * 1000,
			"this pays {} sats, more than --max-sats {}",
			msat.div_ceil(1000),
			args.max_sats
		);
		Some(msat)
	} else {
		None
	};

	let uri = NostrWalletConnectUri::parse(args.uri.trim())
		.context("invalid connection string, expected nostr+walletconnect://...")?;
	let wallet = Wallet::connect(uri, Duration::from_secs(args.timeout))
		.await
		.context("failed to connect to the wallet's relays")?;
	let result = exchange(&wallet, &args, params, spend_msat).await;
	wallet.disconnect().await;
	result
}

async fn exchange(
	wallet: &Wallet,
	args: &RequestArgs,
	params: Value,
	spend_msat: Option<u64>,
) -> Result<Answer> {
	let info = wallet.info_event().await.context("failed to read the wallet's info event")?;
	let advertised = |scheme: Scheme| {
		info.as_ref()
			.and_then(|event| event.tags.iter().find(|tag| tag.kind() == "encryption"))
			.and_then(|tag| tag.content())
			.is_some_and(|schemes| schemes.split_whitespace().any(|s| s == scheme.as_str()))
	};
	let encryption = match args.encryption.as_deref() {
		None if advertised(Scheme::Nip44) => Encryption::Tagged(Scheme::Nip44),
		None | Some("none") => Encryption::Untagged,
		Some("nip44_v2") => Encryption::Tagged(Scheme::Nip44),
		Some("nip04") => Encryption::Tagged(Scheme::Nip04),
		Some(other) => Encryption::Unsupported(Box::leak(other.to_owned().into_boxed_str())),
	};

	if let Some(msat) = spend_msat {
		let network = wallet
			.send(Request::new("get_info", encryption))
			.await
			.ok()
			.and_then(|reply| reply.result()?.get("network")?.as_str().map(str::to_owned));
		match network.as_deref() {
			Some("mainnet") => bail!("the wallet is on mainnet; nwc-check never spends there"),
			None => bail!("the wallet didn't report its network, so nothing is paid"),
			Some(network) => {
				eprintln!("Paying up to {} sats on {network}", msat.div_ceil(1000));
			}
		}
	}

	let mut request = Request::new(&args.method, encryption).params(params);
	if args.expired {
		request = request.expiration(Timestamp::from_secs(Timestamp::now().as_secs() - 60));
	}
	if args.stale {
		request = request.created_at(Timestamp::from_secs(Timestamp::now().as_secs() - 60 * 60));
	}
	if args.unknown_client {
		request = request.signer(Keys::generate());
	}
	let signed = wallet.sign(request).map_err(|error| anyhow!("{error}"))?;
	let started = Instant::now();
	let reply = wallet.deliver(&signed).await;
	let ms = started.elapsed().as_millis();

	let reply = match reply {
		Ok(reply) => reply,
		Err(error) => {
			if !args.json {
				eprintln!("→ {} {}", args.method, signed.event().id);
			}
			bail!("{error} ({ms} ms)");
		}
	};
	if args.json {
		println!("{}", reply.body);
	} else {
		print(
			&signed.event().id.to_hex(),
			&args.method,
			encryption_name(signed.event()),
			&reply,
			ms,
		);
	}
	Ok(if reply.error().is_some() { Answer::Error } else { Answer::Result })
}

fn encryption_name(event: &nostr_sdk::prelude::Event) -> String {
	event
		.tags
		.iter()
		.find(|tag| tag.kind() == "encryption")
		.and_then(|tag| tag.content())
		.unwrap_or("none (NIP-04)")
		.to_owned()
}

fn print(id: &str, method: &str, encryption: String, reply: &Reply, ms: u128) {
	println!("Request  {method}");
	println!("  event       {id}");
	println!("  encryption  {encryption}");
	println!("Reply    {ms} ms, {}", reply.scheme.as_str());
	println!("  event       {}", reply.event.id);
	let body = serde_json::to_string_pretty(&reply.body).unwrap_or_default();
	for line in body.lines() {
		println!("  {line}");
	}
}

/// The most a spending request can pay, so it can be checked against --max-sats before sending.
fn spend_msat(method: &str, params: &Value) -> Result<u64> {
	let amount = |value: &Value| value.get("amount").and_then(Value::as_u64);
	let invoice = |value: &Value| -> Result<u64> {
		if let Some(amount) = amount(value) {
			return Ok(amount);
		}
		let bolt11 =
			value.get("invoice").and_then(Value::as_str).context("no invoice in params")?;
		let invoice =
			Bolt11Invoice::from_str(bolt11).map_err(|e| anyhow!("invalid invoice: {e}"))?;
		invoice.amount_milli_satoshis().context("the invoice has no amount; set amount in params")
	};
	let keysend = |value: &Value| amount(value).context("keysend params need an amount in msats");
	let each = |key: &str, one: &dyn Fn(&Value) -> Result<u64>| -> Result<u64> {
		let items = params
			.get(key)
			.and_then(Value::as_array)
			.with_context(|| format!("no {key} array in params"))?;
		items.iter().map(one).sum()
	};
	match method {
		"pay_invoice" => invoice(params),
		"pay_keysend" => keysend(params),
		"multi_pay_invoice" => each("invoices", &invoice),
		"multi_pay_keysend" => each("keysends", &keysend),
		_ => Ok(0),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn spending_is_summed_from_params() {
		let keysends = json!({ "keysends": [{ "amount": 1000 }, { "amount": 2500 }] });
		assert_eq!(spend_msat("multi_pay_keysend", &keysends).unwrap(), 3500);
		assert_eq!(
			spend_msat("pay_invoice", &json!({ "invoice": "x", "amount": 7000 })).unwrap(),
			7000
		);
		assert!(spend_msat("pay_keysend", &json!({ "pubkey": "02" })).is_err());
		assert!(spend_msat("pay_invoice", &json!({ "invoice": "not an invoice" })).is_err());
	}
}
