use super::{Context, tracked};
use crate::check::{Check, Level, Outcome, Severity, Spec};
use crate::loadtest;

/// Small enough that nwc-check never becomes the attack.
pub const BURST: usize = 60;

const RATE_LIMIT: Check = Check::new(
	"SAFE-15",
	Level::Should,
	Severity::Medium,
	Spec::Safety,
	"A burst of requests is rate limited and the wallet recovers",
	"A leaked connection or a buggy app can flood the wallet with requests that cost it storage, CPU or fees.",
);

pub const CHECKS: &[&Check] = &[&RATE_LIMIT];

pub async fn run(ctx: &Context) -> Vec<Outcome> {
	if !ctx.flood {
		return vec![RATE_LIMIT.skip(
			"off by default, since it can trip alerts (--with-flood, or the app's load test option)",
		)];
	}
	vec![tracked(flood(ctx)).await]
}

async fn flood(ctx: &Context) -> Outcome {
	let burst = match loadtest::burst(&ctx.wallet, ctx.encryption(), "get_info", BURST).await {
		Ok(burst) => burst,
		Err(error) => return RATE_LIMIT.skip(error.to_string()),
	};
	let loadtest::Tally { answered, limited, silent, rejected, .. } = burst.tally;
	if rejected > 0 {
		return RATE_LIMIT.skip(format!(
			"the relays turned away {rejected} of {BURST} requests, so the wallet never saw the burst"
		));
	}
	if let Some(stalled) = burst.stalled {
		return RATE_LIMIT.fail(format!("stopped answering after {BURST} requests: {stalled}"));
	}

	let tally = format!("{limited} RATE_LIMITED, {answered} answered, {silent} unanswered");
	if limited > 0 {
		RATE_LIMIT.pass(format!("{tally}; then get_info replied"))
	} else if silent > 0 {
		RATE_LIMIT.fail(format!("{tally}: requests were dropped without RATE_LIMITED"))
	} else {
		RATE_LIMIT.fail(format!("all {BURST} requests were answered: {tally}"))
	}
}
