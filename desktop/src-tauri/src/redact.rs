//! Last line of defense: nothing leaves for the page with a connection secret in it.

use std::sync::{Arc, Mutex};

use serde::Serialize;
use serde_json::Value;

const URI_PREFIXES: [&str; 2] = ["nostr+walletconnect:", "nostrwalletconnect:"];
const HIDDEN: &str = "[hidden]";

#[derive(Clone, Default)]
pub struct Redactor {
	/// Shared by clones, so a secret added later is hidden everywhere.
	secrets: Arc<Mutex<Vec<String>>>,
}

impl Redactor {
	pub fn hide(&self, secret: String) {
		self.secrets.lock().unwrap_or_else(|e| e.into_inner()).push(secret);
	}

	pub fn text(&self, text: &str) -> String {
		let mut clean = text.to_owned();
		for secret in self.secrets.lock().unwrap_or_else(|e| e.into_inner()).iter() {
			clean = clean.replace(secret, HIDDEN);
		}
		for prefix in URI_PREFIXES {
			while let Some(start) = clean.find(prefix) {
				let end = clean[start..]
					.find(|c: char| c.is_whitespace() || c == '"')
					.map_or(clean.len(), |length| start + length);
				clean.replace_range(start..end, HIDDEN);
			}
		}
		clean
	}

	pub fn value<T: Serialize>(&self, data: &T) -> Result<Value, String> {
		let mut value = serde_json::to_value(data).map_err(|error| error.to_string())?;
		self.scrub(&mut value);
		Ok(value)
	}

	fn scrub(&self, value: &mut Value) {
		match value {
			Value::String(text) => *text = self.text(text),
			Value::Array(items) => items.iter_mut().for_each(|item| self.scrub(item)),
			Value::Object(fields) => {
				*fields = std::mem::take(fields)
					.into_iter()
					.map(|(key, mut field)| {
						self.scrub(&mut field);
						(self.text(&key), field)
					})
					.collect();
			}
			_ => {}
		}
	}
}

#[cfg(test)]
mod tests {
	use serde_json::json;

	use super::*;

	#[test]
	fn secrets_and_connection_strings_are_hidden() {
		let redactor = Redactor::default();
		redactor.hide("abc123".to_owned());
		let value = json!({
			"echo": ["secret=abc123", "got nostr+walletconnect://pk?secret=other here"],
			"abc123": 1,
		});
		let clean = redactor.value(&value).unwrap().to_string();
		assert!(!clean.contains("abc123") && !clean.contains("other"), "{clean}");
		assert!(clean.contains("got [hidden] here"), "{clean}");
	}
}
