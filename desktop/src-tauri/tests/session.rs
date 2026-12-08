#[path = "../../../tests/support/mod.rs"]
#[allow(dead_code)]
mod support;

use nostr_sdk::prelude::MockRelay;
use nwc_check_desktop::session::{RequestInput, RunInput, Session};

use crate::support::{Bugs, MockNetwork, MockWallet};

fn request(method: &str, params: &str) -> RequestInput {
	RequestInput {
		method: method.to_owned(),
		params: params.to_owned(),
		encryption: "auto".to_owned(),
		expired: false,
		stale: false,
		unknown_client: false,
		allow_spend: false,
		max_sats: 100,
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

	let input = RunInput { only: vec!["DISC".into()], strict: false, payments: None };
	let mut sections = 0;
	let run = session.run_checks(input, |_| sections += 1).await.unwrap();
	seen += &session.redactor.value(&run).unwrap().to_string();
	seen += &session.report().unwrap();

	assert_eq!(sections, 1);
	assert!(run.summary.passed > 0);
	assert!(!seen.contains(&secret) && !seen.contains("secret="), "secret leaked");

	let refused = session.request(request("pay_keysend", r#"{"amount":1000}"#)).await;
	assert!(refused.is_err_and(|error| error.contains("spending is off")));
}

#[tokio::test]
async fn a_bad_connection_string_is_not_echoed() {
	let error =
		Session::connect("nostr+walletconnect://nope?secret=hunter2", |_| {}).await.err().unwrap();
	assert!(!error.contains("hunter2"), "{error}");
}
