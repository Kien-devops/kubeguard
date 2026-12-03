use std::net::SocketAddr;

use tokio::net::TcpListener;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

use kubeguard::{
    k8s,
    server::{build_router, AppState},
    sync,
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let bind_addr: SocketAddr = std::env::var("KUBEGUARD_ADDR")
        .unwrap_or_else(|_| "0.0.0.0:8080".to_string())
        .parse()?;

    let state = match k8s::init_client().await {
        Ok((client, info)) => {
            info!(
                mode = ?info.mode,
                version = %info.git_version,
                namespace = %info.default_namespace,
                "Connected to Kubernetes API server"
            );
            let default_ns = std::env::var("KUBEGUARD_NAMESPACE")
                .unwrap_or_else(|_| "kubeguard-system".to_string());
            let state = AppState::new(Some(client.clone()), Some(info), None);
            sync::spawn_monitor_loop(
                client,
                default_ns,
                state.snapshot.clone(),
                state.updates_tx.clone(),
            );
            state
        }
        Err(err) => {
            warn!(error = %err, "Could not connect to Kubernetes API server on startup");
            AppState::new(None, None, Some(err.to_string()))
        }
    };

    let app = build_router(state);
    let listener = TcpListener::bind(bind_addr).await?;
    info!(%bind_addr, "KubeGuard HTTP server listening");

    axum::serve(listener, app).await?;
    Ok(())
}
