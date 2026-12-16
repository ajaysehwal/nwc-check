//! One connected wallet. The connection strings live here and are never handed to the page.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use nostr::nips::nip47::NostrWalletConnectUri;
use nwc_check::check::{Outcome, Summary};
use nwc_check::checks::{self, Context, Payments, Selection};
use nwc_check::loadtest;
use nwc_check::report::Report;
use nwc_check::request::{self, Options};
use nwc_check::wallet::{Encryption, Request, Scheme, Wallet};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::redact::Redactor;

const TIMEOUT: Duration = Duration::from_secs(10);
const UNSUPPORTED_SCHEME: &str = "nwc_check_unsupported";

#[derive(Serialize)]
pub struct WalletInfo {
	pub wallet: String,
	pub relays: Vec<String>,
	pub methods: Vec<String>,
	pub encryption: Vec<String>,
	pub network: Option<String>,
	pub get_info: Option<Value>,
	pub problem: Option<String>,
}

#[derive(Deserialize)]
pub struct RequestInput {
	pub method: String,
	pub params: String,
	pub encryption: String,
	pub expired: bool,
	pub stale: bool,
	pub unknown_client: bool,
	pub allow_mainnet: bool,
}

#[derive(Serialize)]
pub struct RequestOutput {
	pub request_id: String,
	pub request_encryption: String,
	pub reply_id: Option<String>,
	pub reply_encryption: Option<&'static str>,
	pub body: Option<Value>,
	pub error: Option<String>,
	pub ms: u128,
}

#[derive(Deserialize)]
pub struct RunInput {
	pub only: Vec<String>,
	pub strict: bool,
	/// Lets SAFE-15 send its burst.
	pub flood: bool,
	pub payments: Option<PaymentsInput>,
}

/// Who the wallet pays during payment checks.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CounterpartyInput {
	Lnd { url: String, macaroon: PathBuf, cert: Option<PathBuf> },
	Address { address: String },
}

#[derive(Deserialize)]
pub struct PaymentsInput {
	pub counterparty: CounterpartyInput,
	pub amount_sats: u64,
	pub max_sats: u64,
	pub budget_sats: Option<u64>,
	pub allow_mainnet: bool,
}

#[derive(Deserialize)]
pub struct LoadInput {
	pub method: String,
	pub count: usize,
}

#[derive(Serialize)]
pub struct Progress {
	pub section: &'static str,
	pub outcomes: Vec<Outcome>,
}

#[derive(Serialize)]
pub struct RunOutput {
	pub summary: Summary,
	pub payments: String,
	pub ms: u128,
}

pub struct Session {
	uri: NostrWalletConnectUri,
	readonly: Mutex<Option<NostrWalletConnectUri>>,
	wallet: Wallet,
	pub redactor: Redactor,
	report: Mutex<Option<String>>,
}

fn parse(uri: &str, name: &str) -> Result<NostrWalletConnectUri, String> {
	// The parser's error is dropped on purpose: it may quote the input.
	NostrWalletConnectUri::parse(uri.trim())
		.map_err(|_| format!("Invalid {name}. Expected nostr+walletconnect://..."))
}

async fn open(uri: &NostrWalletConnectUri) -> Result<Wallet, String> {
	Wallet::connect(uri.clone(), TIMEOUT)
		.await
		.map_err(|error| format!("Failed to connect to the relays: {error}"))
}

impl Session {
	/// `on_step` reports what is being waited for, since a silent wallet takes the full timeout.
	pub async fn connect(
		uri: &str,
		on_step: impl Fn(&'static str),
	) -> Result<(Self, WalletInfo), String> {
		let uri = parse(uri, "connection string")?;
		let redactor = Redactor::default();
		redactor.hide(uri.secret.to_secret_hex());

		on_step("relays");
		let wallet = open(&uri).await?;
		let readonly = Mutex::new(None);
		let session = Self { uri, readonly, wallet, redactor, report: Mutex::new(None) };
		let info = session.info(on_step).await?;
		Ok((session, info))
	}

	/// A second connection without pay_invoice, for SAFE-05.
	pub fn set_readonly(&self, uri: &str) -> Result<(), String> {
		let uri = parse(uri, "read-only connection string")?;
		self.redactor.hide(uri.secret.to_secret_hex());
		*self.readonly.lock().unwrap_or_else(|e| e.into_inner()) = Some(uri);
		Ok(())
	}

	async fn info(&self, on_step: impl Fn(&'static str)) -> Result<WalletInfo, String> {
		on_step("info");
		let event = self
			.wallet
			.info_event()
			.await
			.map_err(|error| format!("Failed to read the wallet's info event: {error}"))?;
		let words = |text: &str| text.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
		let methods = event.as_ref().map(|event| words(&event.content)).unwrap_or_default();
		let encryption = event
			.as_ref()
			.and_then(|event| event.tags.iter().find(|tag| tag.kind() == "encryption"))
			.and_then(|tag| tag.content())
			.map(words)
			.unwrap_or_default();
		let scheme = if encryption.iter().any(|name| name == Scheme::Nip44.as_str()) {
			Encryption::Tagged(Scheme::Nip44)
		} else {
			Encryption::Untagged
		};

		on_step("get_info");
		let reply = self.wallet.send(Request::new("get_info", scheme)).await;
		let (get_info, problem) = match reply {
			Ok(reply) => match reply.error_code() {
				Some(code) => (None, Some(format!("get_info replied with {code}"))),
				None => (reply.result().cloned(), None),
			},
			Err(error) => (None, Some(format!("get_info failed: {error}"))),
		};
		let network = get_info
			.as_ref()
			.and_then(|result| result.get("network"))
			.and_then(Value::as_str)
			.map(str::to_owned);

		Ok(WalletInfo {
			wallet: self.uri.public_key.to_hex(),
			relays: self.wallet.relays(),
			methods,
			encryption,
			network,
			get_info,
			problem,
		})
	}

	pub async fn request(&self, input: RequestInput) -> Result<RequestOutput, String> {
		let params = match input.params.trim() {
			"" => json!({}),
			params => serde_json::from_str(params)
				.map_err(|error| format!("Params aren't valid JSON: {error}"))?,
		};
		let encryption = match input.encryption.as_str() {
			"auto" => None,
			"none" => Some("none"),
			"nip04" => Some("nip04"),
			"nip44_v2" => Some("nip44_v2"),
			_ => Some(UNSUPPORTED_SCHEME),
		};
		let options = Options {
			method: input.method.trim().to_owned(),
			params,
			encryption,
			expired: input.expired,
			stale: input.stale,
			unknown_client: input.unknown_client,
			// Sending a payment by hand is the consent; only mainnet asks for more.
			allow_spend: true,
			allow_mainnet: input.allow_mainnet,
			max_sats: u64::MAX,
		};
		let sent =
			request::send(&self.wallet, &options).await.map_err(|error| format!("{error:#}"))?;
		let reply = sent.reply.as_ref().ok();
		Ok(RequestOutput {
			request_id: sent.event.id.to_hex(),
			request_encryption: sent.encryption().to_owned(),
			reply_id: reply.map(|reply| reply.event.id.to_hex()),
			reply_encryption: reply.map(|reply| reply.scheme.as_str()),
			body: reply.map(|reply| reply.body.clone()),
			error: sent.reply.as_ref().err().map(ToString::to_string),
			ms: sent.ms,
		})
	}

	pub async fn run_checks(
		&self,
		input: RunInput,
		mut on_progress: impl FnMut(Progress),
	) -> Result<RunOutput, String> {
		if input.only.is_empty() {
			return Err("Select at least one check".to_owned());
		}
		let selection = Selection::new(&input.only, &[])?;
		let started = Instant::now();
		let payments = match &input.payments {
			Some(chosen) => Some(payments(chosen).await?),
			None => None,
		};

		let mut ctx = Context::load(open(&self.uri).await?, None)
			.await
			.map_err(|error| format!("Failed to query the wallet: {error}"))?
			.with_selection(selection.clone());
		let readonly = self.readonly.lock().unwrap_or_else(|e| e.into_inner()).clone();
		if let Some(readonly) = &readonly {
			ctx = ctx.with_readonly(open(readonly).await?);
		}
		ctx = match payments {
			Some(payments) => ctx.with_payments(payments),
			None => ctx.block_payments("spending is off"),
		};
		if input.flood {
			ctx = ctx.with_flood();
		}
		let payments = match &ctx.payments {
			Ok(payments) if payments.network == "mainnet" => {
				"Payments on MAINNET with real funds".to_owned()
			}
			Ok(payments) => format!("Payments on {}", payments.network),
			Err(reason) => format!("No payments: {reason}"),
		};

		let mut results = Vec::new();
		checks::run_by_section(&ctx, |section, mut outcomes| {
			outcomes.retain(|outcome| selection.includes(outcome.id));
			if !outcomes.is_empty() {
				results.extend(outcomes.iter().cloned());
				on_progress(Progress { section: section.title(), outcomes });
			}
		})
		.await;
		ctx.disconnect().await;

		let summary = Summary::of(&results);
		let ms = started.elapsed().as_millis();
		let report = Report::new(
			self.uri.public_key.to_hex(),
			self.wallet.relays(),
			ms,
			input.strict,
			results,
		);
		*self.report.lock().unwrap_or_else(|e| e.into_inner()) =
			Some(self.redactor.text(&report.to_html()));
		Ok(RunOutput { summary, payments, ms })
	}

	pub async fn burst(&self, input: LoadInput) -> Result<loadtest::Burst, String> {
		let encryption = self.encryption().await?;
		loadtest::burst(&self.wallet, encryption, &input.method, input.count)
			.await
			.map_err(|error| error.to_string())
	}

	pub async fn latency(&self, input: LoadInput) -> Result<loadtest::Latency, String> {
		let encryption = self.encryption().await?;
		loadtest::latency(&self.wallet, encryption, &input.method, input.count)
			.await
			.map_err(|error| error.to_string())
	}

	async fn encryption(&self) -> Result<Encryption, String> {
		let event = self
			.wallet
			.info_event()
			.await
			.map_err(|error| format!("Failed to read the wallet's info event: {error}"))?;
		let nip44 = event
			.as_ref()
			.and_then(|event| event.tags.iter().find(|tag| tag.kind() == "encryption"))
			.and_then(|tag| tag.content())
			.is_some_and(|names| names.split_whitespace().any(|n| n == Scheme::Nip44.as_str()));
		Ok(if nip44 { Encryption::Tagged(Scheme::Nip44) } else { Encryption::Untagged })
	}

	pub fn report(&self) -> Option<String> {
		self.report.lock().unwrap_or_else(|e| e.into_inner()).clone()
	}
}

async fn payments(input: &PaymentsInput) -> Result<Payments, String> {
	let (amount, max) = (input.amount_sats, input.max_sats);
	let payments = match &input.counterparty {
		CounterpartyInput::Lnd { url, macaroon, cert } => {
			Payments::from_lnd(url, macaroon, cert.as_deref(), amount, max).await
		}
		CounterpartyInput::Address { address } => {
			Payments::from_address(address, amount, max).await
		}
	};
	Ok(payments
		.map_err(|error| format!("{error:#}"))?
		.with_wallet_budget(input.budget_sats.map(|sats| sats.saturating_mul(1000)))
		.with_mainnet(input.allow_mainnet))
}
