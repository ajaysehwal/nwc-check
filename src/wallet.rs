use std::fmt;
use std::pin::Pin;
use std::time::{Duration, Instant};

use futures::Stream;
use nostr::nips::nip47::NostrWalletConnectUri;
use nostr::nips::{nip04, nip44};
use nostr_sdk::prelude::RelayUrl;
use nostr_sdk::prelude::{
	Client, Event, EventBuilder, EventId, Filter, FinalizeEvent, Keys, Kind, PublicKey,
	ReqExitPolicy, SecretKey, StreamExt, Tag, Timestamp,
};
use serde_json::{Value, json};

use crate::evidence::{self, Exchange};

/// The client loses relay acknowledgements when too many publishes wait at once.
const IN_FLIGHT: usize = 50;

type Responses =
	Pin<Box<dyn Stream<Item = (RelayUrl, Result<Event, nostr_sdk::error::Error>)> + Send>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scheme {
	Nip44,
	Nip04,
}

impl Scheme {
	pub fn as_str(self) -> &'static str {
		match self {
			Self::Nip44 => "nip44_v2",
			Self::Nip04 => "nip04",
		}
	}
}

#[derive(Clone, Copy, Debug)]
pub enum Encryption {
	Tagged(Scheme),
	Untagged,
	Unsupported(&'static str),
}

impl Encryption {
	fn scheme(self) -> Scheme {
		match self {
			Self::Tagged(scheme) => scheme,
			Self::Untagged => Scheme::Nip04,
			Self::Unsupported(_) => Scheme::Nip44,
		}
	}

	fn tag(self) -> Option<&'static str> {
		match self {
			Self::Tagged(scheme) => Some(scheme.as_str()),
			Self::Untagged => None,
			Self::Unsupported(name) => Some(name),
		}
	}
}

#[derive(Clone, Debug)]
pub struct Request {
	method: String,
	params: Value,
	encryption: Encryption,
	expiration: Option<Timestamp>,
	created_at: Option<Timestamp>,
	signer: Option<Keys>,
}

impl Request {
	pub fn new(method: impl Into<String>, encryption: Encryption) -> Self {
		Self {
			method: method.into(),
			params: json!({}),
			encryption,
			expiration: None,
			created_at: None,
			signer: None,
		}
	}

	pub fn params(mut self, params: Value) -> Self {
		self.params = params;
		self
	}

	pub fn expiration(mut self, expiration: Timestamp) -> Self {
		self.expiration = Some(expiration);
		self
	}

	/// Sign the request as if it was made at this time, instead of now.
	pub fn created_at(mut self, created_at: Timestamp) -> Self {
		self.created_at = Some(created_at);
		self
	}

	pub fn signer(mut self, signer: Keys) -> Self {
		self.signer = Some(signer);
		self
	}

	pub fn method(&self) -> &str {
		&self.method
	}
}

#[derive(Clone, Debug)]
pub struct Reply {
	pub request_id: EventId,
	pub client: PublicKey,
	pub event: Event,
	pub scheme: Scheme,
	pub body: Value,
}

impl Reply {
	pub fn result_type(&self) -> Option<&str> {
		self.body.get("result_type").and_then(Value::as_str)
	}

	pub fn error(&self) -> Option<&Value> {
		self.body.get("error").filter(|error| !error.is_null())
	}

	pub fn error_code(&self) -> Option<&str> {
		self.error().and_then(|error| error.get("code")).and_then(Value::as_str)
	}

	pub fn result(&self) -> Option<&Value> {
		self.body.get("result").filter(|result| !result.is_null())
	}
}

#[derive(Debug)]
pub enum WalletError {
	NoReply,
	NoETag,
	Rejected(String),
	Undecryptable,
	InvalidJson(String),
	Relay(String),
}

impl fmt::Display for WalletError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Self::NoReply => write!(f, "no reply before the timeout"),
			Self::NoETag => write!(f, "reply has no e tag referencing the request"),
			Self::Rejected(reason) => write!(f, "relays rejected the request: {reason}"),
			Self::Undecryptable => write!(f, "reply could not be decrypted"),
			Self::InvalidJson(error) => write!(f, "reply is not valid JSON: {error}"),
			Self::Relay(error) => write!(f, "relay error: {error}"),
		}
	}
}

impl std::error::Error for WalletError {}

fn relay_error(error: impl fmt::Display) -> WalletError {
	WalletError::Relay(error.to_string())
}

pub struct Signed {
	event: Event,
	method: String,
	scheme: Scheme,
	signer: Keys,
}

impl Signed {
	/// The signed request event, as published.
	pub fn event(&self) -> &Event {
		&self.event
	}
}

pub struct Redelivery {
	pub echoed: bool,
	pub reply: Option<Reply>,
}

pub struct Wallet {
	client: Client,
	uri: NostrWalletConnectUri,
	keys: Keys,
	timeout: Duration,
}

impl Wallet {
	pub async fn connect(
		uri: NostrWalletConnectUri,
		timeout: Duration,
	) -> Result<Self, WalletError> {
		let client = Client::default();
		for relay in &uri.relays {
			client.add_relay(relay.as_str()).await.map_err(relay_error)?;
		}
		client.connect().and_wait(timeout).await;
		let keys = Keys::new(uri.secret.clone());
		Ok(Self { client, uri, keys, timeout })
	}

	pub fn public_key(&self) -> PublicKey {
		self.uri.public_key
	}

	pub fn relays(&self) -> Vec<String> {
		self.uri.relays.iter().map(ToString::to_string).collect()
	}

	pub async fn info_event(&self) -> Result<Option<Event>, WalletError> {
		let filter = Filter::new().kind(Kind::WalletConnectInfo).author(self.uri.public_key);
		let events =
			self.client.fetch_events(filter).timeout(self.timeout).await.map_err(relay_error)?;
		Ok(events.into_iter().max_by_key(|event| event.created_at))
	}

	pub async fn send(&self, request: Request) -> Result<Reply, WalletError> {
		self.deliver(&self.sign(request)?).await
	}

	pub fn sign(&self, request: Request) -> Result<Signed, WalletError> {
		let signer = request.signer.clone().unwrap_or_else(|| self.keys.clone());
		let event = self.build_event(&request, &signer)?;
		Ok(Signed { event, method: request.method, scheme: request.encryption.scheme(), signer })
	}

	pub async fn deliver(&self, signed: &Signed) -> Result<Reply, WalletError> {
		let started = Instant::now();
		let reply = self.exchange(signed).await;
		self.record(signed, reply.as_ref().ok(), started);
		reply
	}

	async fn exchange(&self, signed: &Signed) -> Result<Reply, WalletError> {
		let mut replies = self.replies(signed).await?;
		// Replies without an e tag never match the filter above, so watch for them separately.
		let mut untagged = self
			.client
			.stream_events(
				Filter::new().kind(Kind::WalletConnectResponse).author(self.uri.public_key),
			)
			.timeout(self.timeout)
			.policy(ReqExitPolicy::WaitDurationAfterEOSE(self.timeout))
			.await
			.map_err(relay_error)?;
		self.publish(signed).await?;

		loop {
			tokio::select! {
				reply = replies.next() => {
					let (_, response) = reply.ok_or(WalletError::NoReply)?;
					return self.open(signed, response.map_err(relay_error)?);
				}
				Some((_, Ok(response))) = untagged.next() => {
					if self.is_untagged_reply(signed, response) {
						return Err(WalletError::NoETag);
					}
				}
			}
		}
	}

	/// Publishes every request at once and collects the replies on one subscription, so a burst
	/// doesn't open a subscription per request. Results are in the order of `requests`.
	pub async fn burst(&self, requests: Vec<Request>) -> Vec<Result<Reply, WalletError>> {
		let started = Instant::now();
		let signed: Vec<Result<Signed, WalletError>> =
			requests.into_iter().map(|request| self.sign(request)).collect();
		let ids: Vec<EventId> = signed.iter().flatten().map(|signed| signed.event.id).collect();
		let filter =
			Filter::new().kind(Kind::WalletConnectResponse).author(self.uri.public_key).events(ids);
		// A large burst takes a wallet a while to work through.
		let count = u32::try_from(signed.len()).unwrap_or(u32::MAX);
		let window = self.timeout * 3 + Duration::from_millis(100).saturating_mul(count);
		let mut replies = match self
			.client
			.stream_events(filter)
			.timeout(window)
			.policy(ReqExitPolicy::WaitDurationAfterEOSE(window))
			.await
		{
			Ok(replies) => replies,
			Err(error) => {
				let error = relay_error(error).to_string();
				return signed.iter().map(|_| Err(WalletError::Relay(error.clone()))).collect();
			}
		};

		let publishing: Vec<_> = signed
			.iter()
			.map(|signed| async move {
				match signed {
					Ok(signed) => self.publish(signed).await,
					Err(error) => Err(WalletError::Relay(error.to_string())),
				}
			})
			.collect();
		let published: Vec<_> =
			futures::stream::iter(publishing).buffered(IN_FLIGHT).collect().await;
		let mut results: Vec<Option<Result<Reply, WalletError>>> =
			published.into_iter().map(|published| published.err().map(Err)).collect();

		while results.iter().any(Option::is_none) {
			// Gives up once replies stop arriving, not after a fixed time.
			let response = match tokio::time::timeout(self.timeout, replies.next()).await {
				Ok(Some((_, Ok(response)))) => response,
				Ok(Some(_)) => continue,
				Ok(None) | Err(_) => break,
			};
			let index = response.tags.event_ids().find_map(|id| {
				signed.iter().position(|s| s.as_ref().is_ok_and(|s| s.event.id == id))
			});
			if let Some(index) = index.filter(|&index| results[index].is_none()) {
				let Ok(request) = &signed[index] else { continue };
				results[index] = Some(self.open(request, response));
			}
		}

		for (signed, result) in signed.iter().zip(&results) {
			if let Ok(signed) = signed {
				let reply = result.as_ref().and_then(|result| result.as_ref().ok());
				self.record(signed, reply, started);
			}
		}
		results.into_iter().map(|result| result.unwrap_or(Err(WalletError::NoReply))).collect()
	}

	fn is_untagged_reply(&self, signed: &Signed, response: Event) -> bool {
		response.tags.event_ids().next().is_none()
			&& self
				.open(signed, response)
				.is_ok_and(|reply| reply.result_type() == Some(signed.method.as_str()))
	}

	pub async fn redeliver(&self, signed: &Signed) -> Result<Redelivery, WalletError> {
		let started = Instant::now();
		let redelivery = self.echo(signed).await;
		let reply = redelivery.as_ref().ok().and_then(|redelivery| redelivery.reply.as_ref());
		self.record(signed, reply, started);
		redelivery
	}

	fn record(&self, signed: &Signed, reply: Option<&Reply>, started: Instant) {
		evidence::record(Exchange {
			method: signed.method.clone(),
			request: signed.event.id.to_hex(),
			reply: reply.map(|reply| reply.event.id.to_hex()),
			ms: started.elapsed().as_millis().try_into().unwrap_or(u64::MAX),
		});
	}

	async fn echo(&self, signed: &Signed) -> Result<Redelivery, WalletError> {
		let mut echoes = self
			.client
			.stream_events(Filter::new().id(signed.event.id))
			.timeout(self.timeout)
			.policy(ReqExitPolicy::WaitForEvents(1))
			.await
			.map_err(relay_error)?;
		let mut replies = self.replies(signed).await?;
		self.publish(signed).await?;
		let (echo, reply) = tokio::join!(echoes.next(), replies.next());
		let reply = match reply {
			Some((_, response)) => Some(self.open(signed, response.map_err(relay_error)?)?),
			None => None,
		};
		Ok(Redelivery { echoed: echo.is_some(), reply })
	}

	async fn replies(&self, signed: &Signed) -> Result<Responses, WalletError> {
		let filter = Filter::new()
			.kind(Kind::WalletConnectResponse)
			.author(self.uri.public_key)
			.event(signed.event.id);
		self.client
			.stream_events(filter)
			.timeout(self.timeout)
			.policy(ReqExitPolicy::WaitForEvents(1))
			.await
			.map_err(relay_error)
	}

	async fn publish(&self, signed: &Signed) -> Result<(), WalletError> {
		let output = self.client.send_event(&signed.event).await.map_err(relay_error)?;
		if output.success.is_empty() {
			let reasons: Vec<String> = output.failed.into_values().collect();
			return Err(WalletError::Rejected(reasons.join("; ")));
		}
		Ok(())
	}

	fn open(&self, signed: &Signed, response: Event) -> Result<Reply, WalletError> {
		let (scheme, plaintext) = decrypt(signed.signer.secret_key(), &response, signed.scheme)?;
		let body = serde_json::from_str(&plaintext)
			.map_err(|error| WalletError::InvalidJson(error.to_string()))?;
		Ok(Reply {
			request_id: signed.event.id,
			client: signed.signer.public_key(),
			event: response,
			scheme,
			body,
		})
	}

	pub async fn disconnect(self) {
		self.client.shutdown().await;
	}

	fn build_event(&self, request: &Request, signer: &Keys) -> Result<Event, WalletError> {
		let payload = json!({ "method": request.method, "params": request.params }).to_string();
		let wallet = &self.uri.public_key;
		let content = match request.encryption.scheme() {
			Scheme::Nip44 => {
				nip44::encrypt(signer.secret_key(), wallet, payload, nip44::Version::V2)
					.map_err(relay_error)?
			}
			Scheme::Nip04 => {
				nip04::encrypt(signer.secret_key(), wallet, payload).map_err(relay_error)?
			}
		};

		let mut builder =
			EventBuilder::new(Kind::WalletConnectRequest, content).tag(Tag::public_key(*wallet));
		if let Some(name) = request.encryption.tag() {
			builder = builder.tag(Tag::parse(["encryption", name]).map_err(relay_error)?);
		}
		if let Some(expiration) = request.expiration {
			builder = builder.tag(Tag::expiration(expiration));
		}
		if let Some(created_at) = request.created_at {
			builder = builder.custom_created_at(created_at);
		}
		builder.finalize(signer).map_err(relay_error)
	}
}

fn decrypt(
	secret: &SecretKey,
	event: &Event,
	expected: Scheme,
) -> Result<(Scheme, String), WalletError> {
	let attempt = |scheme| match scheme {
		Scheme::Nip44 => nip44::decrypt(secret, &event.pubkey, &event.content).ok(),
		Scheme::Nip04 => nip04::decrypt(secret, &event.pubkey, &event.content).ok(),
	};
	let other = if expected == Scheme::Nip44 { Scheme::Nip04 } else { Scheme::Nip44 };
	[expected, other]
		.into_iter()
		.find_map(|scheme| attempt(scheme).map(|plaintext| (scheme, plaintext)))
		.ok_or(WalletError::Undecryptable)
}
