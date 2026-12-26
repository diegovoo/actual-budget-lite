//! Binary entry point: parse config, open the account DB, serve.

use actual_relay::config::Config;
use actual_relay::state::AppState;
use actual_relay::{sync_store, NormalizedMakeService};
use tokio::net::TcpListener;
use tracing::{info, Level};

fn parse_log_level() -> Level {
    let raw = std::env::var("RUST_LOG").unwrap_or_default();
    // Accept both plain levels ("debug") and target-scoped directives
    // ("actual_relay=debug") without pulling in regex via `env-filter`.
    let token = raw
        .split(',')
        .filter_map(|part| {
            let p = part.trim();
            if p.is_empty() {
                None
            } else {
                Some(p.rsplit_once('=').map(|(_, lvl)| lvl).unwrap_or(p))
            }
        })
        .next()
        .unwrap_or("info");
    match token.to_ascii_lowercase().as_str() {
        "trace" => Level::TRACE,
        "debug" => Level::DEBUG,
        "warn" | "warning" => Level::WARN,
        "error" => Level::ERROR,
        _ => Level::INFO,
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    tracing_subscriber::fmt()
        .with_max_level(parse_log_level())
        .init();

    let config = Config::from_env_and_args();
    info!(
        "actual-relay {} starting: data_dir={} web_dir={} port={}",
        env!("CARGO_PKG_VERSION"),
        config.data_dir.display(),
        config.web_dir.display(),
        config.port
    );
    let state = match AppState::new(config.clone()) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("failed to initialize relay state: {e}");
            std::process::exit(1);
        }
    };

    let listener = match TcpListener::bind((config.host.as_str(), config.port)).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!(
                "failed to bind {}:{}: {e}",
                config.host, config.port
            );
            std::process::exit(1);
        }
    };
    let bound = listener
        .local_addr()
        .map(|a| a.to_string())
        .unwrap_or_else(|_| format!("{}:{}", config.host, config.port));
    info!("listening on http://{bound} (LAN/Tailscale only, do not port-forward)");

    let state_for_shutdown = state.clone();
    axum::serve(listener, NormalizedMakeService::new(state))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");

    info!("shutting down, checkpointing databases");
    sync_store::checkpoint_cached_groups();
    if let Err(e) = state_for_shutdown.db().checkpoint() {
        tracing::warn!("account database checkpoint on shutdown failed: {e}");
    };
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        } else {
            std::future::pending::<()>().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}
