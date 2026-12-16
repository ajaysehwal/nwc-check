mod budget;
mod discovery;
mod encryption;
mod errors;
mod flood;
mod invoices;
mod ledger;
mod nwc13;
mod payments;
mod response;
mod safety;

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::Context as _;
use futures::StreamExt;
use futures::stream::FuturesUnordered;
use nostr_sdk::prelude::Event;

use crate::check::{Check, Outcome};
use crate::counterparty::{Counterparty, LightningAddress, Lnd};
use crate::evidence::{Evidence, Exchange, track};
use crate::wallet::{Encryption, Reply, Request, Scheme, Wallet, WalletError};

pub const UNKNOWN_METHOD: &str = "nwc_check_unknown_method";
pub const NOT_SELECTED: &str = "not selected";
pub const NO_COUNTERPARTY: &str = "no counterparty (see --lnd-url or --counterparty-address)";

pub struct Payments {
	pub node: Box<dyn Counterparty>,
	pub network: String,
	pub amount_msat: u64,
	pub wallet_budget_msat: Option<u64>,
	allow_mainnet: bool,
	remaining_msat: Mutex<u64>,
}

impl Payments {
	pub fn new(
		node: Box<dyn Counterparty>,
		network: String,
		amount_msat: u64,
		max_msat: u64,
	) -> Self {
		Self {
			node,
			network,
			amount_msat,
			wallet_budget_msat: None,
			allow_mainnet: false,
			remaining_msat: Mutex::new(max_msat),
		}
	}

	/// Payments through an LND node, after checking that its macaroon can make them.
	pub async fn from_lnd(
		url: &str,
		macaroon: &Path,
		tls_cert: Option<&Path>,
		amount_sats: u64,
		max_sats: u64,
	) -> anyhow::Result<Self> {
		let node = Lnd::new(url, macaroon, tls_cert, Duration::from_secs(60))?;
		node.check_access().await.context("the counterparty LND node can't be used")?;
		let info = node.info().await.context("failed to query the counterparty LND node")?;
		Ok(Self::new(Box::new(node), info.network, amount_sats * 1000, max_sats * 1000))
	}

	/// Payments to a Lightning address, which the wallet can pay but which can't pay the wallet.
	pub async fn from_address(
		address: &str,
		amount_sats: u64,
		max_sats: u64,
	) -> anyhow::Result<Self> {
		let node = LightningAddress::new(address, Duration::from_secs(60))?;
		let info = node
			.info()
			.await
			.with_context(|| format!("failed to get an invoice from {}", node.address()))?;
		Ok(Self::new(Box::new(node), info.network, amount_sats * 1000, max_sats * 1000))
	}

	/// Lets payment checks run on mainnet, where they move real funds.
	pub fn with_mainnet(mut self, allow: bool) -> Self {
		self.allow_mainnet = allow;
		self
	}

	pub fn with_wallet_budget(mut self, budget_msat: Option<u64>) -> Self {
		self.wallet_budget_msat = budget_msat;
		self
	}

	pub fn reserve(&self, payments: u64) -> Result<(), String> {
		self.reserve_msat(self.amount_msat * payments)
	}

	pub fn reserve_msat(&self, needed: u64) -> Result<(), String> {
		let mut remaining = self.remaining_msat.lock().unwrap_or_else(|e| e.into_inner());
		if *remaining < needed {
			return Err(format!("would go over --max-sats ({} sats left)", *remaining / 1000));
		}
		*remaining -= needed;
		Ok(())
	}
}

/// Which checks a run includes, by ID prefix: `--only` and `--skip`.
#[derive(Clone, Debug, Default)]
pub struct Selection {
	only: Vec<String>,
	skip: Vec<String>,
}

impl Selection {
	/// Fails on a prefix that matches no check, so a typo doesn't quietly run nothing.
	pub fn new(only: &[String], skip: &[String]) -> Result<Self, String> {
		let normalize = |prefixes: &[String]| -> Result<Vec<String>, String> {
			prefixes
				.iter()
				.map(|prefix| prefix.trim().to_uppercase())
				.filter(|prefix| !prefix.is_empty())
				.map(|prefix| match catalog().iter().any(|check| check.id.starts_with(&prefix)) {
					true => Ok(prefix),
					false => Err(format!("no check matches {prefix} (see nwc-check list)")),
				})
				.collect()
		};
		Ok(Self { only: normalize(only)?, skip: normalize(skip)? })
	}

	pub fn includes(&self, id: &str) -> bool {
		let matches = |prefixes: &[String]| prefixes.iter().any(|prefix| id.starts_with(prefix));
		(self.only.is_empty() || matches(&self.only)) && !matches(&self.skip)
	}

	pub fn count(&self) -> usize {
		catalog().iter().filter(|check| self.includes(check.id)).count()
	}
}

pub struct Context {
	pub wallet: Wallet,
	pub info: Option<Event>,
	pub methods: Vec<String>,
	pub schemes: Vec<String>,
	pub expected_network: Option<String>,
	pub get_info: Result<Reply, WalletError>,
	pub unknown_method: Result<Reply, WalletError>,
	pub payments: Result<Payments, String>,
	pub readonly: Option<Wallet>,
	pub selection: Selection,
	pub flood: bool,
	shared: Vec<Exchange>,
}

impl Context {
	pub async fn load(
		wallet: Wallet,
		expected_network: Option<String>,
	) -> Result<Self, WalletError> {
		let info = wallet.info_event().await?;
		let methods: Vec<String> = info
			.as_ref()
			.map(|event| event.content.split_whitespace().map(str::to_owned).collect())
			.unwrap_or_default();
		let schemes: Vec<String> = info
			.as_ref()
			.and_then(|event| event.tags.iter().find(|tag| tag.kind() == "encryption"))
			.and_then(|tag| tag.content())
			.map(|value| value.split_whitespace().map(str::to_owned).collect())
			.unwrap_or_default();

		let encryption = preferred_encryption(&schemes);
		let ((get_info, unknown_method), evidence) = track(async {
			tokio::join!(
				wallet.send(Request::new("get_info", encryption)),
				wallet.send(Request::new(UNKNOWN_METHOD, encryption)),
			)
		})
		.await;

		Ok(Self {
			wallet,
			info,
			methods,
			schemes,
			expected_network,
			get_info,
			unknown_method,
			payments: Err(NO_COUNTERPARTY.to_owned()),
			readonly: None,
			selection: Selection::default(),
			flood: false,
			shared: evidence.exchanges,
		})
	}

	pub fn with_payments(mut self, payments: Payments) -> Self {
		self.payments = match self.network() {
			None if !payments.allow_mainnet => {
				Err("the wallet didn't report its network".to_owned())
			}
			Some("mainnet") if !payments.allow_mainnet => {
				Err("the wallet is on mainnet and mainnet payments aren't allowed".to_owned())
			}
			_ if payments.network == "mainnet" && !payments.allow_mainnet => {
				Err("the counterparty is on mainnet and mainnet payments aren't allowed".to_owned())
			}
			Some(network) if network != payments.network => Err(format!(
				"the wallet is on {network} but the counterparty is on {}",
				payments.network
			)),
			_ => Ok(payments),
		};
		self
	}

	pub fn with_selection(mut self, selection: Selection) -> Self {
		self.selection = selection;
		self
	}

	/// Whether any of `checks` is part of this run.
	pub fn wants(&self, checks: &[&Check]) -> bool {
		checks.iter().any(|check| self.selection.includes(check.id))
	}

	pub fn with_readonly(mut self, wallet: Wallet) -> Self {
		self.readonly = Some(wallet);
		self
	}

	/// Allows SAFE-15 to send a burst of requests.
	pub fn with_flood(mut self) -> Self {
		self.flood = true;
		self
	}

	pub async fn disconnect(self) {
		if let Some(readonly) = self.readonly {
			readonly.disconnect().await;
		}
		self.wallet.disconnect().await;
	}

	pub fn block_payments(mut self, reason: impl Into<String>) -> Self {
		self.payments = Err(reason.into());
		self
	}

	pub fn network(&self) -> Option<&str> {
		self.get_info.as_ref().ok()?.result()?.get("network")?.as_str()
	}

	/// Exchanges made while loading that several checks rely on, such as get_info.
	pub fn shared(&self, method: &str) -> Vec<Exchange> {
		self.shared.iter().filter(|exchange| exchange.method == method).cloned().collect()
	}

	/// The connection's remaining budget in msats, from get_budget or --budget-sats, or None
	/// when it has no budget or none is known.
	pub async fn remaining_budget(&self) -> Result<Option<u64>, String> {
		if self.supports("get_budget") {
			let reply = self.wallet.send(Request::new("get_budget", self.encryption())).await;
			let result = match &reply {
				Ok(reply) if reply.error().is_none() => reply.result().cloned().unwrap_or_default(),
				_ => return Err(describe(&reply)),
			};
			let field = |name| result.get(name).and_then(serde_json::Value::as_u64);
			if let Some(total) = field("total_budget") {
				return Ok(Some(total.saturating_sub(field("used_budget").unwrap_or(0))));
			}
		}
		Ok(self.payments.as_ref().ok().and_then(|payments| payments.wallet_budget_msat))
	}

	pub fn supports(&self, method: &str) -> bool {
		self.methods.iter().any(|m| m == method)
	}

	pub fn advertises(&self, scheme: Scheme) -> bool {
		self.schemes.iter().any(|s| s == scheme.as_str())
	}

	pub fn encryption(&self) -> Encryption {
		preferred_encryption(&self.schemes)
	}
}

fn preferred_encryption(schemes: &[String]) -> Encryption {
	if schemes.iter().any(|s| s == Scheme::Nip44.as_str()) {
		Encryption::Tagged(Scheme::Nip44)
	} else {
		Encryption::Untagged
	}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
	Discovery,
	Encryption,
	Responses,
	Errors,
	Safety,
	Invoices,
	Payments,
	Nwc13,
	Ledger,
	Budget,
	Flood,
}

impl Section {
	pub const ALL: [Section; 11] = [
		Self::Discovery,
		Self::Encryption,
		Self::Responses,
		Self::Errors,
		Self::Safety,
		Self::Invoices,
		Self::Payments,
		Self::Nwc13,
		Self::Ledger,
		Self::Budget,
		Self::Flood,
	];

	pub fn title(self) -> &'static str {
		match self {
			Self::Discovery => "Discovery",
			Self::Encryption => "Encryption",
			Self::Responses => "Responses",
			Self::Errors => "Errors",
			Self::Safety => "Safety",
			Self::Invoices => "Invoices",
			Self::Payments => "Payments",
			Self::Nwc13 => "Connection budget (NWC-13)",
			Self::Ledger => "Ledger",
			Self::Budget => "Budget",
			Self::Flood => "Rate limits",
		}
	}

	pub fn checks(self) -> &'static [&'static Check] {
		match self {
			Self::Discovery => discovery::CHECKS,
			Self::Encryption => encryption::CHECKS,
			Self::Responses => response::CHECKS,
			Self::Errors => errors::CHECKS,
			Self::Safety => safety::CHECKS,
			Self::Invoices => invoices::CHECKS,
			Self::Payments => payments::CHECKS,
			Self::Nwc13 => nwc13::CHECKS,
			Self::Ledger => ledger::CHECKS,
			Self::Budget => budget::CHECKS,
			Self::Flood => flood::CHECKS,
		}
	}

	async fn run(self, ctx: &Context) -> Vec<Outcome> {
		let mut outcomes =
			if ctx.wants(self.checks()) { self.outcomes(ctx).await } else { Vec::new() };
		// Checks that shared work with a selected one still report "not selected".
		for check in self.checks() {
			if !ctx.selection.includes(check.id) {
				outcomes.retain(|outcome| outcome.id != check.id);
				outcomes.push(check.skip(NOT_SELECTED));
			}
		}
		let order = |id: &str| self.checks().iter().position(|check| check.id == id);
		outcomes.sort_by_key(|outcome| order(outcome.id));
		for outcome in &mut outcomes {
			outcome.section = self.title();
		}
		outcomes
	}

	async fn outcomes(self, ctx: &Context) -> Vec<Outcome> {
		match self {
			Self::Discovery => discovery::run(ctx).await,
			Self::Encryption => encryption::run(ctx).await,
			Self::Responses => response::run(ctx).await,
			Self::Errors => errors::run(ctx).await,
			Self::Safety => safety::run(ctx).await,
			Self::Invoices => invoices::run(ctx).await,
			Self::Payments => payments::run(ctx).await,
			Self::Nwc13 => nwc13::run(ctx).await,
			Self::Ledger => ledger::run(ctx).await,
			Self::Budget => budget::run(ctx).await,
			Self::Flood => flood::run(ctx).await,
		}
	}
}

pub fn catalog() -> Vec<&'static Check> {
	Section::ALL.iter().flat_map(|section| section.checks().iter().copied()).collect()
}

pub async fn run_by_section(ctx: &Context, mut on_section: impl FnMut(Section, Vec<Outcome>)) {
	// Ledger compares balances, Budget uses up the budget and a flood can get later requests
	// rate limited, so each runs on its own at the end.
	let (together, after) = Section::ALL.split_at(Section::ALL.len() - 3);
	let mut pending: FuturesUnordered<_> = together
		.iter()
		.enumerate()
		.map(|(index, section)| async move { (index, section.run(ctx).await) })
		.collect();

	let mut ready: Vec<Option<Vec<Outcome>>> = vec![None; together.len()];
	let mut next = 0;
	while let Some((index, outcomes)) = pending.next().await {
		ready[index] = Some(outcomes);
		while let Some(outcomes) = ready.get_mut(next).and_then(Option::take) {
			on_section(together[next], outcomes);
			next += 1;
		}
	}
	for section in after {
		on_section(*section, section.run(ctx).await);
	}
}

pub async fn run(ctx: &Context) -> Vec<Outcome> {
	let mut all = Vec::new();
	run_by_section(ctx, |_, outcomes| all.extend(outcomes)).await;
	all
}

/// Something a check function returns, so its evidence can be attached to every outcome in it.
trait Attach {
	fn attach(self, evidence: &Evidence) -> Self;
}

impl Attach for Outcome {
	fn attach(self, evidence: &Evidence) -> Self {
		self.with(evidence)
	}
}

impl<const N: usize> Attach for [Outcome; N] {
	fn attach(self, evidence: &Evidence) -> Self {
		self.map(|outcome| outcome.with(evidence))
	}
}

impl Attach for Vec<Outcome> {
	fn attach(self, evidence: &Evidence) -> Self {
		self.into_iter().map(|outcome| outcome.with(evidence)).collect()
	}
}

/// Runs `future` only when `check` is part of this run, so an unselected check sends nothing.
async fn when_selected(
	ctx: &Context,
	check: &Check,
	future: impl Future<Output = Outcome>,
) -> Outcome {
	if ctx.wants(&[check]) { future.await } else { check.skip(NOT_SELECTED) }
}

/// Runs a check function and attaches the exchanges it made to its outcomes.
async fn tracked<T: Attach>(future: impl Future<Output = T>) -> T {
	let (outcomes, evidence) = track(future).await;
	outcomes.attach(&evidence)
}

fn state(result: &serde_json::Value) -> &str {
	match result.get("state").and_then(serde_json::Value::as_str) {
		Some(state) => state,
		None if result.get("settled_at").is_some_and(|at| !at.is_null()) => "settled",
		None => "pending",
	}
}

const OVER_BUDGET: &str = "the connection's budget is used up (QUOTA_EXCEEDED)";

fn over_budget(reply: &Result<Reply, WalletError>) -> bool {
	matches!(reply, Ok(reply) if reply.error_code() == Some("QUOTA_EXCEEDED"))
}

fn describe(reply: &Result<Reply, WalletError>) -> String {
	match reply {
		Ok(reply) => match reply.error_code() {
			Some(code) => format!("replied with error {code}"),
			None => "replied successfully".to_owned(),
		},
		Err(error) => error.to_string(),
	}
}

#[cfg(test)]
mod tests {
	use super::Selection;

	fn selection(only: &[&str], skip: &[&str]) -> Selection {
		let owned = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<Vec<_>>();
		Selection::new(&owned(only), &owned(skip)).unwrap()
	}

	#[test]
	fn prefixes_pick_checks() {
		let safe = selection(&["safe"], &[]);
		assert!(safe.includes("SAFE-03") && !safe.includes("DISC-01"));
		let exact = selection(&["CORE-01"], &[]);
		assert!(exact.includes("CORE-01") && !exact.includes("CORE-02"));
		assert!(selection(&[], &[]).includes("DISC-01"));
	}

	#[test]
	fn skip_wins_over_only() {
		let selection = selection(&["SAFE"], &["SAFE-02"]);
		assert!(selection.includes("SAFE-03") && !selection.includes("SAFE-02"));
	}

	#[test]
	fn unknown_prefixes_are_rejected() {
		let error = Selection::new(&["CORE-99".to_owned()], &[]).unwrap_err();
		assert!(error.contains("CORE-99"), "{error}");
		assert!(Selection::new(&[], &["NOPE".to_owned()]).is_err());
	}
}
