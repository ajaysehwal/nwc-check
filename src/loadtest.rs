//! Load tests with read-only methods and capped sizes, so nwc-check stays a test, not an attack.

use std::time::{Duration, Instant};

use anyhow::{Result, ensure};
use serde::Serialize;

use crate::wallet::{Encryption, Request, Wallet, WalletError};

/// Methods that only read, so repeating them changes nothing.
pub const METHODS: [&str; 4] = ["get_info", "get_balance", "get_budget", "list_transactions"];
pub const MAX_BURST: usize = 1000;
pub const MAX_SAMPLES: usize = 50;
const RECOVERY: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Tally {
	pub sent: usize,
	/// Replied with a result, or an error other than RATE_LIMITED.
	pub answered: usize,
	pub limited: usize,
	/// No usable reply.
	pub silent: usize,
	/// Turned away by the relays, so the wallet never saw them.
	pub rejected: usize,
}

#[derive(Debug, Serialize)]
pub struct Burst {
	pub tally: Tally,
	pub ms: u128,
	/// Why the wallet stopped answering after the burst, if it did.
	pub stalled: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Latency {
	/// Round trip of each request in order; None when it got no reply.
	pub samples: Vec<Option<u64>>,
	pub min: Option<u64>,
	pub median: Option<u64>,
	pub p95: Option<u64>,
	pub max: Option<u64>,
}

fn validate(method: &str, count: usize, max: usize) -> Result<()> {
	ensure!(METHODS.contains(&method), "load tests only send read-only methods, not {method}");
	ensure!((1..=max).contains(&count), "send between 1 and {max} requests");
	Ok(())
}

/// Sends `count` requests at once, then checks that the wallet still answers. The recovery
/// check is skipped when the relays turned requests away, since the burst never arrived.
pub async fn burst(
	wallet: &Wallet,
	encryption: Encryption,
	method: &str,
	count: usize,
) -> Result<Burst> {
	validate(method, count, MAX_BURST)?;
	let started = Instant::now();
	let requests = (0..count).map(|_| Request::new(method, encryption)).collect();
	let mut tally = Tally { sent: count, ..Tally::default() };
	for reply in wallet.burst(requests).await {
		match reply {
			Ok(reply) if reply.error_code() == Some("RATE_LIMITED") => tally.limited += 1,
			Ok(_) => tally.answered += 1,
			Err(WalletError::Rejected(_) | WalletError::Relay(_)) => tally.rejected += 1,
			Err(_) => tally.silent += 1,
		}
	}
	let ms = started.elapsed().as_millis();

	let mut stalled = None;
	if tally.rejected == 0 {
		tokio::time::sleep(RECOVERY).await;
		if let Err(error) = wallet.send(Request::new(method, encryption)).await {
			stalled = Some(format!("{method} {}s later got {error}", RECOVERY.as_secs()));
		}
	}
	Ok(Burst { tally, ms, stalled })
}

/// Sends `count` requests one after another and times each.
pub async fn latency(
	wallet: &Wallet,
	encryption: Encryption,
	method: &str,
	count: usize,
) -> Result<Latency> {
	validate(method, count, MAX_SAMPLES)?;
	let mut samples = Vec::with_capacity(count);
	for _ in 0..count {
		let started = Instant::now();
		let reply = wallet.send(Request::new(method, encryption)).await;
		let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
		samples.push(reply.is_ok().then_some(ms));
	}
	Ok(summarize(samples))
}

fn summarize(samples: Vec<Option<u64>>) -> Latency {
	let mut sorted: Vec<u64> = samples.iter().flatten().copied().collect();
	sorted.sort_unstable();
	// Nearest rank: the smallest sample that at least `percent` of them don't exceed.
	let rank = |percent: usize| {
		sorted.get((sorted.len() * percent).div_ceil(100).saturating_sub(1)).copied()
	};
	Latency {
		min: sorted.first().copied(),
		median: rank(50),
		p95: rank(95),
		max: sorted.last().copied(),
		samples,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn latency_ignores_lost_replies() {
		let latency = summarize(vec![Some(30), None, Some(10), Some(20), Some(40)]);
		assert_eq!((latency.min, latency.median, latency.p95, latency.max), {
			(Some(10), Some(20), Some(40), Some(40))
		});
		assert_eq!(summarize(vec![None]).median, None);
	}

	#[test]
	fn only_read_only_methods_within_limits() {
		assert!(validate("get_info", MAX_BURST, MAX_BURST).is_ok());
		assert!(validate("pay_invoice", 1, MAX_BURST).is_err());
		assert!(validate("make_invoice", 1, MAX_BURST).is_err());
		assert!(validate("get_info", 0, MAX_BURST).is_err());
		assert!(validate("get_info", MAX_BURST + 1, MAX_BURST).is_err());
	}
}
