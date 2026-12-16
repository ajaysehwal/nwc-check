#[path = "../../../tests/support/mod.rs"]
#[allow(dead_code)]
mod support;

use nostr_sdk::prelude::MockRelay;
use nwc_check_desktop::session::{
	CounterpartyInput, LoadInput, PaymentsInput, RequestInput, RunInput, Session,
};

use crate::support::lnurl::AddressServer;
use crate::support::{Bugs, MockCounterparty, MockNetwork, MockWallet};

fn request(method: &str, params: &str) -> RequestInput {
	RequestInput {
		method: method.to_owned(),
		params: params.to_owned(),
		encryption: "auto".to_owned(),
		expired: false,
		stale: false,
		unknown_client: false,
		allow_mainnet: false,
	}
}

#[tokio::test]
async fn a_session_never_returns_the_secret() {
	let relay = MockRelay::run().await.unwrap();
	let connections =
		MockWallet::start(&relay, Bugs::default(), MockNetwork::default(), None).await;
	let uri = connections.uri.to_string();
	let secret = uri.split("secret=").nth(1).unwrap().split('&').next().unwrap().to_owned();

	let (session, info) = Session::connect(&uri, |_| {}).await.unwrap();
	session.set_readonly(&connections.readonly.to_string()).unwrap();
	let mut seen = session.redactor.value(&info).unwrap().to_string();

	let params = format!(r#"{{"amount":1000,"description":"{uri}"}}"#);
	let output = session.request(request("make_invoice", &params)).await.unwrap();
	seen += &session.redactor.value(&output).unwrap().to_string();

	let input = RunInput { only: vec!["DISC".into()], strict: false, flood: false, payments: None };
	let mut sections = 0;
	let run = session.run_checks(input, |_| sections += 1).await.unwrap();
	seen += &session.redactor.value(&run).unwrap().to_string();
	seen += &session.report().unwrap();

	assert_eq!(sections, 1);
	assert!(run.summary.passed > 0);
	assert!(!seen.contains(&secret) && !seen.contains("secret="), "secret leaked");
}

#[tokio::test]
async fn a_bad_connection_string_is_not_echoed() {
	let error =
		Session::connect("nostr+walletconnect://nope?secret=hunter2", |_| {}).await.err().unwrap();
	assert!(!error.contains("hunter2"), "{error}");
}

#[tokio::test]
async fn load_tests_count_rate_limited_replies() {
	let relay = MockRelay::run().await.unwrap();
	let connections =
		MockWallet::start(&relay, Bugs::default(), MockNetwork::default(), None).await;
	let (session, _) = Session::connect(&connections.uri.to_string(), |_| {}).await.unwrap();
	let input = |method: &str, count| LoadInput { method: method.to_owned(), count };

	let burst = session.burst(input("get_info", 30)).await.unwrap();
	assert_eq!(burst.tally.sent, 30);
	assert!(burst.tally.limited > 0 && burst.stalled.is_none(), "{burst:?}");

	let latency = session.latency(input("get_balance", 3)).await.unwrap();
	assert_eq!(latency.samples.len(), 3);
	assert!(latency.median.is_some());

	let refused = session.burst(input("pay_invoice", 2)).await;
	assert!(refused.is_err_and(|error| error.contains("read-only")));
}

#[tokio::test]
async fn mainnet_spending_needs_its_own_opt_in() {
	let relay = MockRelay::run().await.unwrap();
	let network = MockNetwork::new("mainnet");
	let connections = MockWallet::start(&relay, Bugs::default(), network.clone(), None).await;
	let (session, _) = Session::connect(&connections.uri.to_string(), |_| {}).await.unwrap();
	let pubkey = "02".repeat(33);
	let params = format!(r#"{{"amount":1000,"pubkey":"{pubkey}"}}"#);
	let refused = session.request(request("pay_keysend", &params)).await;
	assert!(refused.is_err_and(|error| error.contains("mainnet opt-in")));

	let mut input = request("pay_keysend", &params);
	input.allow_mainnet = true;
	assert!(session.request(input).await.is_ok());
}

#[tokio::test]
async fn test_network_payments_need_no_opt_in() {
	let relay = MockRelay::run().await.unwrap();
	let connections =
		MockWallet::start(&relay, Bugs::default(), MockNetwork::new("regtest"), None).await;
	let (session, _) = Session::connect(&connections.uri.to_string(), |_| {}).await.unwrap();
	// Well over the limit other paths default to.
	let params = format!(r#"{{"amount":5000000,"pubkey":"{}"}}"#, "02".repeat(33));

	let sent = session.request(request("pay_keysend", &params)).await;
	assert!(sent.is_ok(), "{:?}", sent.err());
}

#[tokio::test]
async fn payment_checks_can_pay_a_lightning_address() {
	let relay = MockRelay::run().await.unwrap();
	let network = MockNetwork::new("regtest");
	let connections = MockWallet::start(&relay, Bugs::default(), network.clone(), None).await;
	let payee = Box::new(MockCounterparty { network: network.clone(), broke: false });
	let address = AddressServer::start(payee, "alice", 0, true).await.unwrap();
	let (session, _) = Session::connect(&connections.uri.to_string(), |_| {}).await.unwrap();

	let input = RunInput {
		only: vec!["PAY-02".into()],
		strict: false,
		flood: false,
		payments: Some(PaymentsInput {
			counterparty: CounterpartyInput::Address { address },
			amount_sats: 10,
			max_sats: 100,
			budget_sats: None,
			allow_mainnet: false,
		}),
	};
	let run = session.run_checks(input, |_| {}).await.unwrap();

	assert_eq!(run.summary.passed, 1, "{}", run.payments);
	assert_eq!(network.moved_msat(), 10_000);
}
