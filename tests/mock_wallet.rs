mod support;

use std::time::Duration;

use nostr_sdk::prelude::{LocalRelayBuilder, RateLimit};
use nwc_check::check::{Outcome, Status};
use nwc_check::checks::{self, Context, Payments, Selection};
use nwc_check::counterparty::{Counterparty, LightningAddress};
use nwc_check::wallet::Wallet;

use crate::support::lnurl::AddressServer;
use crate::support::{Bugs, MockCounterparty, MockNetwork, MockWallet};

const PAYMENT_CHECKS: [&str; 14] = [
	"PAY-01", "PAY-02", "PAY-03", "CORE-04", "CORE-07", "CORE-08", "CORE-09", "SAFE-02", "SAFE-03",
	"SAFE-05", "EXT13-04", "SAFE-04", "SAFE-06", "SAFE-08",
];
const INVOICE_CHECKS: [&str; 5] = ["CORE-01", "CORE-02", "CORE-03", "CORE-04", "CORE-05"];
const NWC13_CHECKS: [&str; 3] = ["EXT13-01", "EXT13-02", "EXT13-03"];

struct Run {
	bugs: Bugs,
	chain: &'static str,
	counterparty: bool,
	broke_counterparty: bool,
	max_sats: u64,
	budget_sats: Option<u64>,
	only: &'static [&'static str],
	allow_mainnet: bool,
	flood: bool,
	/// Keep the relay's default limit of 60 events a minute, even for a flood.
	strict_relay: bool,
	/// Pay a Lightning address instead, with or without LUD-21 verify.
	address: Option<bool>,
}

impl Default for Run {
	fn default() -> Self {
		Self {
			bugs: Bugs::default(),
			chain: "regtest",
			counterparty: true,
			broke_counterparty: false,
			max_sats: 1000,
			budget_sats: Some(100),
			only: &[],
			allow_mainnet: false,
			flood: false,
			strict_relay: false,
			address: None,
		}
	}
}

impl Run {
	async fn checks(self) -> (Vec<Outcome>, MockNetwork) {
		let mut builder = LocalRelayBuilder::default();
		if self.flood && !self.strict_relay {
			// Real relays limit events per connection too; this one lets the whole burst through.
			builder = builder.rate_limit(RateLimit { max_reqs: 500, notes_per_minute: 10_000 });
		}
		let relay = builder.build();
		relay.run().await.unwrap();
		let network = MockNetwork::new(self.chain);
		let budget_msat = self.budget_sats.map(|sats| sats * 1000);
		let connections = MockWallet::start(&relay, self.bugs, network.clone(), budget_msat).await;
		let wallet = Wallet::connect(connections.uri, Duration::from_secs(3)).await.unwrap();
		let readonly = Wallet::connect(connections.readonly, Duration::from_secs(3)).await.unwrap();
		let mut ctx = Context::load(wallet, Some(self.chain.to_owned()))
			.await
			.unwrap()
			.with_readonly(readonly);
		let only: Vec<String> = self.only.iter().map(|id| id.to_string()).collect();
		ctx = ctx.with_selection(Selection::new(&only, &[]).unwrap());
		if self.flood {
			ctx = ctx.with_flood();
		}
		if let Some(verify) = self.address {
			let payee = Box::new(MockCounterparty { network: network.clone(), broke: false });
			let address = AddressServer::start(payee, "alice", 0, verify).await.unwrap();
			let node = LightningAddress::new(&address, Duration::from_secs(3)).unwrap();
			let info = node.info().await.unwrap();
			let payments =
				Payments::new(Box::new(node), info.network, 10_000, self.max_sats * 1000);
			ctx = ctx.with_payments(payments.with_wallet_budget(budget_msat));
		} else if self.counterparty {
			let node = Box::new(MockCounterparty {
				network: network.clone(),
				broke: self.broke_counterparty,
			});
			let payments = Payments::new(node, self.chain.to_owned(), 10_000, self.max_sats * 1000);
			ctx = ctx.with_payments(payments.with_mainnet(self.allow_mainnet));
		}
		(checks::run(&ctx).await, network)
	}
}

fn status(outcomes: &[Outcome], id: &str) -> Status {
	outcomes.iter().find(|outcome| outcome.id == id).map(|outcome| outcome.status).unwrap()
}

#[tokio::test]
async fn compliant_wallet_has_no_failures() {
	let (outcomes, _) = Run::default().checks().await;
	let problems: Vec<&Outcome> = outcomes.iter().filter(|outcome| outcome.is_problem()).collect();
	assert!(problems.is_empty(), "{problems:#?}");
	assert_eq!(outcomes.len(), checks::catalog().len());
	for id in PAYMENT_CHECKS.iter().chain(&INVOICE_CHECKS).chain(&NWC13_CHECKS) {
		assert_eq!(status(&outcomes, id), Status::Pass, "{id}");
	}
}

#[tokio::test]
async fn payment_checks_skip_without_counterparty() {
	let (outcomes, network) = Run { counterparty: false, ..Run::default() }.checks().await;
	for id in PAYMENT_CHECKS {
		assert_eq!(status(&outcomes, id), Status::Skip, "{id}");
	}
	assert_eq!(network.moved_msat(), 0);
}

#[tokio::test]
async fn mainnet_wallet_spends_nothing() {
	let (outcomes, network) = Run { chain: "mainnet", ..Run::default() }.checks().await;
	for id in PAYMENT_CHECKS {
		assert_eq!(status(&outcomes, id), Status::Skip, "{id}");
	}
	assert_eq!(network.moved_msat(), 0);
}

#[tokio::test]
async fn payments_stop_at_max_sats() {
	let (outcomes, network) = Run { max_sats: 15, ..Run::default() }.checks().await;
	let over_budget = outcomes.iter().filter(|outcome| outcome.detail.contains("--max-sats"));
	assert!(over_budget.count() >= 2);
	assert!(network.moved_msat() <= 15_000);
}

#[tokio::test]
async fn counterparty_without_funds_isnt_blamed_on_the_wallet() {
	let (outcomes, _) = Run { broke_counterparty: true, ..Run::default() }.checks().await;
	let problems: Vec<&Outcome> = outcomes.iter().filter(|outcome| outcome.is_problem()).collect();
	assert!(problems.is_empty(), "{problems:#?}");
	assert_eq!(status(&outcomes, "PAY-01"), Status::Skip);
	assert_eq!(status(&outcomes, "PAY-02"), Status::Pass);
}

#[tokio::test]
async fn evidence_names_each_checks_requests() {
	let (outcomes, _) = Run::default().checks().await;
	let find = |id: &str| outcomes.iter().find(|outcome| outcome.id == id).unwrap();

	let nip44 = find("ENC-01");
	assert_eq!(nip44.evidence.len(), 1);
	assert_eq!(nip44.evidence[0].method, "get_info");
	assert!(nip44.evidence[0].reply.is_some());
	assert!(nip44.duration_ms.is_some());

	let result_type = find("RESP-01");
	assert_eq!(result_type.evidence.len(), 1);
	assert_eq!(result_type.evidence[0].method, "get_info");

	let duplicate = find("SAFE-03");
	let payments: Vec<_> =
		duplicate.evidence.iter().filter(|exchange| exchange.method == "pay_invoice").collect();
	assert_eq!(payments.len(), 2);
	assert_eq!(payments[0].request, payments[1].request);

	let info_event = find("DISC-01");
	assert!(info_event.evidence.is_empty());
	assert!(info_event.duration_ms.is_none());
}

#[tokio::test]
async fn wrong_amount_is_reported_in_plain_msats() {
	let bugs = Bugs { wrong_amount: true, ..Bugs::default() };
	let (outcomes, _) = Run { bugs, ..Run::default() }.checks().await;
	let create = outcomes.iter().find(|outcome| outcome.id == "CORE-01").unwrap();
	assert_eq!(create.detail, "invoice is for 22000 msats, asked for 21000");
}

#[tokio::test]
async fn reply_without_e_tag_is_reported() {
	let bugs = Bugs { skip_e_tag: true, ..Bugs::default() };
	let (outcomes, _) = Run { bugs, ..Run::default() }.checks().await;
	let tags = outcomes.iter().find(|outcome| outcome.id == "RESP-04").unwrap();
	assert_eq!(tags.status, Status::Warn);
	assert_eq!(tags.detail, "reply has no e tag");
}

#[tokio::test]
async fn buggy_wallet_is_caught() {
	let (outcomes, _) = Run { bugs: Bugs::all(), ..Run::default() }.checks().await;
	assert_eq!(status(&outcomes, "ERR-01"), Status::Warn);
	assert_eq!(status(&outcomes, "RESP-04"), Status::Warn);
	assert!(matches!(status(&outcomes, "SAFE-01"), Status::Fail | Status::Skip));
	assert_eq!(status(&outcomes, "PAY-03"), Status::Fail);
	for id in INVOICE_CHECKS {
		assert_eq!(status(&outcomes, id), Status::Fail, "{id}");
	}
}

#[tokio::test]
async fn each_bug_is_caught_on_its_own() {
	let none = Bugs::default();
	let cases = [
		("CORE-01", Bugs { wrong_amount: true, ..none }),
		("CORE-01", Bugs { ignores_expiry: true, ..none }),
		("CORE-02", Bugs { ignore_description_hash: true, ..none }),
		("CORE-03", Bugs { lookup_by_hash_only: true, ..none }),
		("CORE-04", Bugs { never_settles: true, ..none }),
		("CORE-05", Bugs { unknown_invoice_error: true, ..none }),
		("SAFE-03", Bugs { pays_duplicates: true, ..none }),
		("SAFE-02", Bugs { racy_budget: true, ..none }),
		("CORE-07", Bugs { no_fees_paid: true, ..none }),
		("CORE-08", Bugs { ignores_amount: true, ..none }),
		("CORE-09", Bugs { hidden_fee: true, ..none }),
		("SAFE-05", Bugs { ignores_permissions: true, ..none }),
		("SAFE-04", Bugs { pays_amount_param: true, ..none }),
		("SAFE-08", Bugs { budget_only_on_pay_invoice: true, ..none }),
		("SAFE-06", Bugs { pays_stale: true, ..none }),
		("EXT13-01", Bugs { budget_missing_from_get_info: true, ..none }),
		("EXT13-02", Bugs { budget_without_total: true, ..none }),
		("EXT13-03", Bugs { renews_at_missing: true, ..none }),
		("EXT13-04", Bugs { budget_ignores_fees: true, ..none }),
	];
	for (id, bugs) in cases {
		let (outcomes, _) = Run { bugs, ..Run::default() }.checks().await;
		let failed: Vec<&str> = outcomes
			.iter()
			.filter(|outcome| outcome.is_problem())
			.map(|outcome| outcome.id)
			.collect();
		assert_eq!(
			failed,
			[id],
			"{:#?}",
			outcomes.iter().filter(|o| o.is_problem()).collect::<Vec<_>>()
		);
	}
}

#[tokio::test]
async fn only_the_selected_check_moves_funds() {
	let (outcomes, network) = Run { only: &["SAFE-03"], ..Run::default() }.checks().await;
	assert_eq!(status(&outcomes, "SAFE-03"), Status::Pass);
	// SAFE-03 pays one 10 sat invoice; any other payment check would move more.
	assert_eq!(network.moved_msat(), 10_000);
	for outcome in outcomes.iter().filter(|outcome| outcome.id != "SAFE-03") {
		assert_eq!(outcome.status, Status::Skip, "{}", outcome.id);
		assert_eq!(outcome.detail, "not selected", "{}", outcome.id);
	}
}

#[tokio::test]
async fn checks_that_share_a_payment_run_together() {
	let (outcomes, network) = Run { only: &["PAY-03"], ..Run::default() }.checks().await;
	assert_eq!(status(&outcomes, "PAY-03"), Status::Pass);
	assert_eq!(status(&outcomes, "PAY-02"), Status::Skip);
	assert_eq!(network.moved_msat(), 10_000);
}

#[tokio::test]
async fn read_only_selection_moves_nothing() {
	let (outcomes, network) = Run { only: &["DISC", "ENC"], ..Run::default() }.checks().await;
	assert!(
		outcomes.iter().filter(|o| o.id.starts_with("DISC")).all(|o| o.detail != "not selected")
	);
	assert_eq!(network.moved_msat(), 0);
}

async fn flood(bugs: Bugs) -> Outcome {
	let (outcomes, _) = Run { bugs, flood: true, ..Run::default() }.checks().await;
	outcomes.into_iter().find(|outcome| outcome.id == "SAFE-15").unwrap()
}

#[tokio::test]
async fn flood_is_off_by_default() {
	let (outcomes, _) = Run::default().checks().await;
	assert_eq!(status(&outcomes, "SAFE-15"), Status::Skip);
}

#[tokio::test]
async fn rate_limited_flood_passes() {
	let outcome = flood(Bugs::default()).await;
	assert_eq!(outcome.status, Status::Pass, "{}", outcome.detail);
	assert_eq!(outcome.evidence.len(), 61);
}

#[tokio::test]
async fn flood_without_rate_limit_warns() {
	let outcome = flood(Bugs { no_rate_limit: true, ..Bugs::default() }).await;
	assert_eq!(outcome.status, Status::Warn);
	assert!(outcome.detail.starts_with("all 60 requests were answered"), "{}", outcome.detail);
}

#[tokio::test]
async fn wallet_that_stops_answering_after_a_flood_is_reported() {
	let outcome = flood(Bugs { stalls_after_flood: true, ..Bugs::default() }).await;
	assert_eq!(outcome.status, Status::Warn);
	assert!(outcome.detail.starts_with("stopped answering"), "{}", outcome.detail);
}

#[tokio::test]
async fn flood_blocked_by_the_relay_is_skipped() {
	let (outcomes, _) = Run { flood: true, strict_relay: true, ..Run::default() }.checks().await;
	let outcome = outcomes.into_iter().find(|outcome| outcome.id == "SAFE-15").unwrap();
	assert_eq!(outcome.status, Status::Skip);
	assert!(outcome.detail.contains("relays turned away"), "{}", outcome.detail);
}

#[tokio::test]
async fn mainnet_opt_in_runs_payment_checks_within_the_limit() {
	let run = Run { chain: "mainnet", allow_mainnet: true, only: &["PAY-02"], ..Run::default() };
	let (outcomes, network) = run.checks().await;
	assert_eq!(status(&outcomes, "PAY-02"), Status::Pass);
	assert_eq!(network.moved_msat(), 10_000);
}

const RECEIVE_CHECKS: [&str; 3] = ["PAY-01", "CORE-04", "CORE-08"];

#[tokio::test]
async fn lightning_address_runs_the_send_side() {
	let (outcomes, network) = Run { address: Some(true), ..Run::default() }.checks().await;
	let problems: Vec<&Outcome> = outcomes.iter().filter(|outcome| outcome.is_problem()).collect();
	assert!(problems.is_empty(), "{problems:#?}");
	for id in ["PAY-02", "PAY-03", "CORE-07", "CORE-09", "SAFE-02", "SAFE-03", "SAFE-05", "SAFE-08"]
	{
		assert_eq!(status(&outcomes, id), Status::Pass, "{id}");
	}
	for id in RECEIVE_CHECKS.iter().chain(&["SAFE-04"]) {
		assert_eq!(status(&outcomes, id), Status::Skip, "{id}");
	}
	assert!(network.moved_msat() > 0);
}

#[tokio::test]
async fn lightning_address_catches_a_bad_preimage() {
	let bugs = Bugs { wrong_preimage: true, ..Bugs::default() };
	let (outcomes, _) = Run { bugs, address: Some(true), ..Run::default() }.checks().await;
	assert_eq!(status(&outcomes, "PAY-03"), Status::Fail);
}

#[tokio::test]
async fn lightning_address_without_verify_relies_on_the_preimage() {
	let (outcomes, _) = Run { address: Some(false), ..Run::default() }.checks().await;
	let problems: Vec<&Outcome> = outcomes.iter().filter(|outcome| outcome.is_problem()).collect();
	assert!(problems.is_empty(), "{problems:#?}");
	let sent = outcomes.iter().find(|outcome| outcome.id == "PAY-02").unwrap();
	assert_eq!(sent.status, Status::Skip);
	assert!(sent.detail.contains("LUD-21"), "{}", sent.detail);
	assert_eq!(status(&outcomes, "PAY-03"), Status::Pass);
}
