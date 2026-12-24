//! Binary entry point: parse config, open the account DB, serve.

use actual_relay::config::Config;
use actual_relay::state::AppState;
use actual_relay::NormalizedMakeService;
use std::net::SocketAddr;
use tokio::net::TcpListener;
use tracing::info;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            std::env::var("RUST_LOG").unwrap_or_else(|_| "actual_relay=info".to_string()),
        )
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
            eprintln!("failed to open account database: {e}");
            std::process::exit(1);
        }
    };

    let addr: SocketAddr = format!("{}:{}", config.host, config.port)
        .parse()
        .expect("invalid listen address");
    let listener = TcpListener::bind(addr).await.expect("failed to bind");
    info!("listening on http://{addr} (LAN/Tailscale only, do not port-forward)");
    let state_for_shutdown = state.clone();
    axum::serve(listener, NormalizedMakeService::new(state))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");
    info!("shutting down, checkpointing account database");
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
