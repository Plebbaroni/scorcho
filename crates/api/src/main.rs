mod config;

use std::{io::IsTerminal, process::ExitCode, time::Duration};

use anyhow::Context;
use axum::{Json, Router, routing::get};
use config::{Config, LogFormat};
use serde::Serialize;
use tokio::{
    net::TcpListener,
    signal::unix::{Signal, SignalKind, signal},
    sync::oneshot,
};
use tower_http::trace::{DefaultMakeSpan, DefaultOnResponse, TraceLayer};
use tracing::{Level, error, info, warn};
use tracing_subscriber::EnvFilter;

/// Kept under the M0 spec's 5 s shutdown budget.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(4);

#[derive(Serialize)]
struct Health {
    status: &'static str,
}

async fn health() -> Json<Health> {
    Json(Health { status: "ok" })
}

fn init_tracing(format: LogFormat) {
    let filter = std::env::var("RUST_LOG")
        .ok()
        .filter(|value| !value.is_empty())
        .and_then(|value| EnvFilter::try_new(value).ok())
        .unwrap_or_else(|| EnvFilter::new("info"));
    let builder = tracing_subscriber::fmt().with_env_filter(filter);
    match format {
        LogFormat::Json => builder.json().init(),
        LogFormat::Pretty => builder
            .compact()
            .with_ansi(std::io::stdout().is_terminal())
            .init(),
    }
}

struct Signals {
    term: Signal,
    int: Signal,
}

impl Signals {
    fn install() -> anyhow::Result<Self> {
        Ok(Self {
            term: signal(SignalKind::terminate()).context("install SIGTERM handler")?,
            int: signal(SignalKind::interrupt()).context("install SIGINT handler")?,
        })
    }

    async fn next(&mut self) -> &'static str {
        tokio::select! {
            _ = self.term.recv() => "SIGTERM",
            _ = self.int.recv() => "SIGINT",
        }
    }
}

enum Shutdown {
    Drained,
    Forced,
}

async fn run(config: Config) -> anyhow::Result<Shutdown> {
    let mut signals = Signals::install()?;

    let app = Router::new().route("/health", get(health)).layer(
        TraceLayer::new_for_http()
            .make_span_with(DefaultMakeSpan::new().level(Level::INFO))
            .on_response(DefaultOnResponse::new().level(Level::INFO)),
    );

    let listener = TcpListener::bind(config.bind)
        .await
        .with_context(|| format!("bind SCORCHO_BIND={}", config.bind))?;
    let addr = listener.local_addr().context("read bound address")?;
    info!(addr = %addr, "listening");

    let (stop, stopped) = oneshot::channel::<()>();
    let server = axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = stopped.await;
        })
        .into_future();
    tokio::pin!(server);

    tokio::select! {
        res = &mut server => return res.context("serve").map(|()| Shutdown::Drained),
        name = signals.next() => info!(signal = name, "shutting down"),
    }
    let _ = stop.send(());

    tokio::select! {
        res = &mut server => res.context("serve").map(|()| Shutdown::Drained),
        () = tokio::time::sleep(SHUTDOWN_GRACE) => {
            warn!(grace_secs = SHUTDOWN_GRACE.as_secs(), "requests still open after grace period, exiting");
            Ok(Shutdown::Forced)
        }
        name = signals.next() => {
            warn!(signal = name, "second signal, exiting without waiting");
            Ok(Shutdown::Forced)
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let config = match Config::from_env() {
        Ok(config) => config,
        Err(err) => {
            init_tracing(LogFormat::Json);
            error!(error = format!("{err:#}"), "invalid SCORCHO_* config");
            return ExitCode::FAILURE;
        }
    };
    init_tracing(config.log_format);

    match run(config).await {
        Ok(Shutdown::Drained) => {
            info!("shutdown complete");
            ExitCode::SUCCESS
        }
        Ok(Shutdown::Forced) => {
            warn!("shutdown forced, open requests dropped");
            ExitCode::SUCCESS
        }
        Err(err) => {
            error!(error = format!("{err:#}"), "fatal");
            ExitCode::FAILURE
        }
    }
}
