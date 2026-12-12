use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use nostr::nips::nip47::NostrWalletConnectUri;
use nwc_check::request::{self, Options, Sent};
use nwc_check::wallet::{Reply, Wallet};
use serde_json::{Value, json};

use crate::cli::RequestArgs;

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
	let options = Options {
		method: args.method,
		params,
		// Lives as long as the process, which sends one request.
		encryption: args.encryption.map(|name| &*Box::leak(name.into_boxed_str())),
		expired: args.expired,
		stale: args.stale,
		unknown_client: args.unknown_client,
		allow_spend: args.allow_spend,
		allow_mainnet: args.allow_mainnet,
		max_sats: args.max_sats,
	};
	if let (Some(msat), true) = (options.spend_limit()?, options.allow_mainnet) {
		let warning = console::style("MAINNET ALLOWED:").red().bold();
		eprintln!("{warning} this can spend up to {} real sats", msat.div_ceil(1000));
	}

	let uri = NostrWalletConnectUri::parse(args.uri.trim())
		.context("invalid connection string, expected nostr+walletconnect://...")?;
	let wallet = Wallet::connect(uri, Duration::from_secs(args.timeout))
		.await
		.context("failed to connect to the wallet's relays")?;
	let sent = request::send(&wallet, &options).await;
	wallet.disconnect().await;
	let sent = sent?;

	if let Some((network, msat)) = &sent.spent_on {
		eprintln!("Sent a payment request for up to {} sats on {network}", msat.div_ceil(1000));
	}
	let reply = match &sent.reply {
		Ok(reply) => reply,
		Err(error) => {
			if !args.json {
				eprintln!("→ {} {}", options.method, sent.event.id);
			}
			bail!("{error} ({} ms)", sent.ms);
		}
	};
	if args.json {
		println!("{}", reply.body);
	} else {
		print(&options.method, &sent, reply);
	}
	Ok(if reply.error().is_some() { Answer::Error } else { Answer::Result })
}

fn print(method: &str, sent: &Sent, reply: &Reply) {
	println!("Request  {method}");
	println!("  event       {}", sent.event.id);
	println!("  encryption  {}", sent.encryption());
	println!("Reply    {} ms, {}", sent.ms, reply.scheme.as_str());
	println!("  event       {}", reply.event.id);
	let body = serde_json::to_string_pretty(&reply.body).unwrap_or_default();
	for line in body.lines() {
		println!("  {line}");
	}
}
