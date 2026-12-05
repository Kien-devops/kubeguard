use std::{net::SocketAddr, time::Duration};

use tokio::net::TcpListener;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

use kubeguard::{
    api::{build_router, AppState},
    k8s, sync,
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
    let default_ns =
        std::env::var("KUBEGUARD_NAMESPACE").unwrap_or_else(|_| "kubeguard-system".to_string());

    let state = match k8s::init_client().await {
        Ok((client, info)) => {
            info!(
                mode = ?info.mode,
                version = %info.git_version,
                namespace = %info.default_namespace,
                "Connected to Kubernetes API server"
            );
            let state = AppState::new(Some(client.clone()), Some(info), None);
            let tx = sync::spawn_monitor_loop(
                client,
                default_ns,
                state.snapshot.clone(),
                state.updates_tx.clone(),
                state.metrics.clone(),
            );
            *state.rescan_tx.write().await = Some(tx);
            state
        }
        Err(err) => {
            warn!(error = %err, "Could not connect to Kubernetes API server on startup; retrying in background");
            let state = AppState::new(None, None, Some(err.to_string()));
            let retry_state = state.clone();
            tokio::spawn(async move {
                let mut backoff = Duration::from_secs(5);
                loop {
                    tokio::time::sleep(backoff).await;
                    match k8s::init_client().await {
                        Ok((client, info)) => {
                            info!(
                                mode = ?info.mode,
                                version = %info.git_version,
                                namespace = %info.default_namespace,
                                "Reconnected to Kubernetes API server"
                            );
                            *retry_state.k8s_client.write().await = Some(client.clone());
                            *retry_state.cluster_info.write().await = Some(info);
                            *retry_state.last_k8s_error.write().await = None;
                            let tx = sync::spawn_monitor_loop(
                                client,
                                default_ns,
                                retry_state.snapshot.clone(),
                                retry_state.updates_tx.clone(),
                                retry_state.metrics.clone(),
                            );
                            *retry_state.rescan_tx.write().await = Some(tx);
                            break;
                        }
                        Err(e) => {
                            *retry_state.last_k8s_error.write().await = Some(e.to_string());
                            backoff = (backoff * 2).min(Duration::from_secs(30));
                        }
                    }
                }
            });
            state
        }
    };

    let app = build_router(state);
    let listener = TcpListener::bind(bind_addr).await?;
    info!(%bind_addr, "KubeGuard HTTP server listening");

    axum::serve(listener, app).await?;
    Ok(())
}
