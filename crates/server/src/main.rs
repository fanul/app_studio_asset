//! Asset Studio server: composition root. Wires SQLite and filesystem storage into the
//! application services and serves the HTTP API and the UI.

mod http;
mod jobs;
mod ui;

use application::{Ctx, Studio};
use infrastructure::{FsFiles, LlmGateway, SqliteStore, Telemetry};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tracing_subscriber::EnvFilter;

fn init_logging() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let builder = tracing_subscriber::fmt().with_env_filter(filter);
    // ASSET_STUDIO_LOG=json gives one JSON object per line for log shippers.
    if std::env::var("ASSET_STUDIO_LOG").is_ok_and(|format| format == "json") {
        builder.json().init();
    } else {
        builder.init();
    }
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("shutdown requested");
}

/// How often the process's memory, processor time and disk use go into the log.
const SAMPLE_EVERY: Duration = Duration::from_secs(60);

async fn sample_resources(telemetry: Arc<Telemetry>) {
    let mut ticks = tokio::time::interval(SAMPLE_EVERY);
    ticks.tick().await; // the first tick is immediate, and the start event covers it
    loop {
        ticks.tick().await;
        telemetry.record("process.sample", telemetry.resources());
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    init_logging();
    let data_dir = PathBuf::from(
        std::env::var("ASSET_STUDIO_DATA_DIR").unwrap_or_else(|_| "data".to_string()),
    );
    let address =
        std::env::var("ASSET_STUDIO_ADDR").unwrap_or_else(|_| "127.0.0.1:4317".to_string());
    std::fs::create_dir_all(&data_dir)?;

    let store = SqliteStore::open(&data_dir.join("studio.sqlite")).await?;
    let files = FsFiles::open(&data_dir)?;
    let studio = Arc::new(Studio::new(store, files));
    let seeded = studio.seed_templates(&Ctx::system()).await?;
    if seeded > 0 {
        tracing::info!(templates = seeded, "seeded starter templates");
    }
    let starters = studio.seed_starters(&Ctx::system()).await?;
    if starters > 0 {
        tracing::info!(characters = starters, "seeded starter characters");
    }

    let listener = tokio::net::TcpListener::bind(&address).await?;
    tracing::info!(address = %listener.local_addr()?, data_dir = %data_dir.display(), "Asset Studio is listening");
    let llm = Arc::new(LlmGateway::open(&data_dir)?);
    if llm.status().ready {
        tracing::info!(model = %llm.status().model, "a language model is connected");
    }
    let telemetry = Arc::new(Telemetry::open(&data_dir)?);
    tracing::info!(log = %telemetry.path().display(), "telemetry is written as one JSON object per line");
    telemetry.record(
        "server.start",
        serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "address": address,
            "model": llm.status().model,
            "resources": telemetry.resources(),
        }),
    );
    tokio::spawn(sample_resources(telemetry.clone()));
    axum::serve(listener, http::router(studio, llm, telemetry))
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}
