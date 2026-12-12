//! Tauri commands. Everything returned to the page goes through the session's redactor.

pub mod redact;
pub mod session;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use nwc_check::checks::Section;
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Mutex;

use crate::session::{LoadInput, RequestInput, RunInput, Session};

#[derive(Default)]
struct App {
	session: Mutex<Option<Arc<Session>>>,
	/// Held while checks run, so two runs can't spend at the same time.
	running: Mutex<()>,
	attempt: AtomicU64,
}

impl App {
	async fn session(&self) -> Result<Arc<Session>, String> {
		self.session.lock().await.clone().ok_or_else(|| "Not connected".to_owned())
	}
}

#[tauri::command]
async fn connect(handle: AppHandle, app: State<'_, App>, uri: String) -> Result<Value, String> {
	let attempt = app.attempt.fetch_add(1, Ordering::SeqCst) + 1;
	let (session, info) = Session::connect(&uri, |step| {
		let _ = handle.emit("connect-step", step);
	})
	.await?;
	let info = session.redactor.value(&info)?;
	let mut current = app.session.lock().await;
	if app.attempt.load(Ordering::SeqCst) != attempt {
		return Err("Cancelled".to_owned());
	}
	*current = Some(Arc::new(session));
	Ok(info)
}

/// Also cancels a connection that is still being made.
#[tauri::command]
async fn disconnect(app: State<'_, App>) -> Result<(), String> {
	app.attempt.fetch_add(1, Ordering::SeqCst);
	app.session.lock().await.take();
	Ok(())
}

#[tauri::command]
async fn set_readonly(app: State<'_, App>, uri: String) -> Result<(), String> {
	app.session().await?.set_readonly(&uri)
}

#[tauri::command]
fn catalog() -> Value {
	Section::ALL
		.iter()
		.map(|section| {
			let checks: Vec<Value> = section
				.checks()
				.iter()
				.map(|check| {
					json!({
						"id": check.id,
						"title": check.title,
						"why": check.why,
						"severity": check.severity,
					})
				})
				.collect();
			json!({ "section": section.title(), "checks": checks })
		})
		.collect()
}

#[tauri::command]
async fn send_request(app: State<'_, App>, input: RequestInput) -> Result<Value, String> {
	let session = app.session().await?;
	match session.request(input).await {
		Ok(output) => session.redactor.value(&output),
		Err(error) => Err(session.redactor.text(&error)),
	}
}

#[tauri::command]
async fn run_checks(
	handle: AppHandle,
	app: State<'_, App>,
	input: RunInput,
) -> Result<Value, String> {
	let _running = app.running.try_lock().map_err(|_| "Checks are already running")?;
	let session = app.session().await?;
	let redactor = session.redactor.clone();
	let result = session
		.run_checks(input, |progress| {
			if let Ok(progress) = redactor.value(&progress) {
				let _ = handle.emit("check-progress", progress);
			}
		})
		.await;
	match result {
		Ok(output) => session.redactor.value(&output),
		Err(error) => Err(session.redactor.text(&error)),
	}
}

/// Load tests share the lock with check runs, so neither skews the other.
#[tauri::command]
async fn load_burst(app: State<'_, App>, input: LoadInput) -> Result<Value, String> {
	let _running = app.running.try_lock().map_err(|_| "Another test is already running")?;
	let session = app.session().await?;
	match session.burst(input).await {
		Ok(output) => session.redactor.value(&output),
		Err(error) => Err(session.redactor.text(&error)),
	}
}

#[tauri::command]
async fn load_latency(app: State<'_, App>, input: LoadInput) -> Result<Value, String> {
	let _running = app.running.try_lock().map_err(|_| "Another test is already running")?;
	let session = app.session().await?;
	match session.latency(input).await {
		Ok(output) => session.redactor.value(&output),
		Err(error) => Err(session.redactor.text(&error)),
	}
}

/// Saves the last run's HTML report to the Downloads folder and returns its path.
#[tauri::command]
async fn save_report(handle: AppHandle, app: State<'_, App>) -> Result<String, String> {
	let report = app.session().await?.report().ok_or("Run the checks first")?;
	let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
	let path = handle
		.path()
		.download_dir()
		.map_err(|error| error.to_string())?
		.join(format!("nwc-check-report-{seconds}.html"));
	std::fs::write(&path, report).map_err(|error| format!("Failed to save: {error}"))?;
	Ok(path.display().to_string())
}

pub fn run() {
	tauri::Builder::default()
		.manage(App::default())
		.invoke_handler(tauri::generate_handler![
			connect,
			disconnect,
			set_readonly,
			catalog,
			send_request,
			run_checks,
			load_burst,
			load_latency,
			save_report
		])
		.run(tauri::generate_context!())
		.expect("failed to start NWC Check");
}
