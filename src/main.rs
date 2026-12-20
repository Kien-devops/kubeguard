use std::{net::SocketAddr, time::Duration};

use tokio::net::TcpListener;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

use kubeguard::{
    api::{build_router, AppState},
    k8s, sync,
};

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sig) => {
                sig.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().nth(1).as_deref() == Some("mcp") {
        return kubeguard::mcp::run_stdio_server().await;
    }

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
            let tx = sync::spawn_monitor_loop_with_ops(
                client,
                default_ns,
                state.snapshot.clone(),
                state.snapshot_json.clone(),
                state.updates_tx.clone(),
                state.metrics.clone(),
                state.silences.clone(),
                Some(sync::MonitorOpsHooks {
                    metrics_history: state.metrics_history.clone(),
                    remediation_policy: state.remediation_policy.clone(),
                    auto_remediation_policy: state.auto_remediation_policy.clone(),
                    mutation_audit: state.mutation_audit.clone(),
                }),
                state.shutdown_rx.clone(),
            );
            *state.rescan_tx.write().await = Some(tx);
            state
        }
        Err(err) => {
            warn!(error = %err, "Could not connect to Kubernetes API server on startup; retrying in background");
            let state = AppState::new(None, None, Some(err.to_string()));
            let retry_state = state.clone();
            let mut retry_shutdown = state.shutdown_rx.clone();
            tokio::spawn(async move {
                let mut backoff = Duration::from_secs(5);
                loop {
                    tokio::select! {
                        res = retry_shutdown.changed() => {
                            if res.is_err() || *retry_shutdown.borrow() {
                                break;
                            }
                        }
                        _ = tokio::time::sleep(backoff) => {}
                    }
                    if *retry_shutdown.borrow() {
                        break;
                    }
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
                            let tx = sync::spawn_monitor_loop_with_ops(
                                client,
                                default_ns,
                                retry_state.snapshot.clone(),
                                retry_state.snapshot_json.clone(),
                                retry_state.updates_tx.clone(),
                                retry_state.metrics.clone(),
                                retry_state.silences.clone(),
                                Some(sync::MonitorOpsHooks {
                                    metrics_history: retry_state.metrics_history.clone(),
                                    remediation_policy: retry_state.remediation_policy.clone(),
                                    auto_remediation_policy: retry_state.auto_remediation_policy.clone(),
                                    mutation_audit: retry_state.mutation_audit.clone(),
                                }),
                                retry_state.shutdown_rx.clone(),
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

    let shutdown_tx = state.shutdown_tx.clone();
    let app = build_router(state);
    let listener = TcpListener::bind(bind_addr).await?;
    info!(%bind_addr, "KubeGuard HTTP server listening");

    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            shutdown_signal().await;
            info!("Shutdown signal received; stopping watchers and releasing leader lease");
            let _ = shutdown_tx.send(true);
            tokio::time::sleep(Duration::from_millis(300)).await;
        })
        .await?;
    Ok(())
}
