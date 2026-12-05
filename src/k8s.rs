use std::{future::Future, path::Path, time::Duration};

use kube::{Client, Config};
use serde::Serialize;
use tracing::debug;

use crate::error::{KubeGuardError, Result};

const IN_CLUSTER_TOKEN_PATH: &str = "/var/run/secrets/kubernetes.io/serviceaccount/token";
pub const DEFAULT_K8S_REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
pub const DEFAULT_K8S_RETRIES: usize = 2;

/// How the Kubernetes client authenticated to the cluster.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum K8sConnectionMode {
    InCluster,
    Kubeconfig,
}

/// Summary of the active Kubernetes cluster connection.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterConnectionInfo {
    pub mode: K8sConnectionMode,
    pub git_version: String,
    pub platform: String,
    pub default_namespace: String,
}

/// Detect whether the process is running inside a Kubernetes pod.
pub fn is_in_cluster() -> bool {
    Path::new(IN_CLUSTER_TOKEN_PATH).exists()
}

/// Initialize a Kubernetes client using in-cluster config when running in a Pod,
/// or local `kubeconfig` otherwise.
pub async fn init_client() -> Result<(Client, ClusterConnectionInfo)> {
    let mode = if is_in_cluster() {
        K8sConnectionMode::InCluster
    } else {
        K8sConnectionMode::Kubeconfig
    };

    let config = tokio::time::timeout(DEFAULT_K8S_REQUEST_TIMEOUT, Config::infer())
        .await
        .map_err(|_| KubeGuardError::Timeout("Config::infer timed out".to_string()))??;
    let default_namespace = config.default_namespace.clone();
    let client = Client::try_from(config)?;
    let version = tokio::time::timeout(DEFAULT_K8S_REQUEST_TIMEOUT, client.apiserver_version())
        .await
        .map_err(|_| KubeGuardError::Timeout("apiserver_version timed out".to_string()))??;

    let info = ClusterConnectionInfo {
        mode,
        git_version: version.git_version,
        platform: version.platform,
        default_namespace,
    };

    Ok((client, info))
}

/// Determine whether a `kube::Error` is transient and safe to retry.
pub fn is_transient_kube_error(err: &kube::Error) -> bool {
    match err {
        kube::Error::Api(resp) => matches!(resp.code, 429 | 500 | 502 | 503 | 504),
        kube::Error::HyperError(_) | kube::Error::Service(_) => true,
        _ => false,
    }
}

/// Execute a Kubernetes async operation with a bounded per-attempt timeout and exponential backoff.
pub async fn retry_k8s<F, Fut, T>(
    operation_name: &str,
    timeout: Duration,
    max_retries: usize,
    mut op: F,
) -> Result<T>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = std::result::Result<T, kube::Error>>,
{
    let mut attempt = 0usize;
    let mut backoff = Duration::from_millis(200);

    loop {
        match tokio::time::timeout(timeout, op()).await {
            Ok(Ok(val)) => return Ok(val),
            Ok(Err(err)) => {
                if attempt < max_retries && is_transient_kube_error(&err) {
                    attempt += 1;
                    debug!(
                        operation = operation_name,
                        attempt,
                        backoff_ms = backoff.as_millis() as u64,
                        error = %err,
                        "Transient Kubernetes API error; retrying"
                    );
                    tokio::time::sleep(backoff).await;
                    backoff = (backoff * 2).min(Duration::from_secs(4));
                    continue;
                }
                return Err(KubeGuardError::Kube(err));
            }
            Err(_) => {
                if attempt < max_retries {
                    attempt += 1;
                    debug!(
                        operation = operation_name,
                        attempt,
                        backoff_ms = backoff.as_millis() as u64,
                        "Kubernetes API request timed out; retrying"
                    );
                    tokio::time::sleep(backoff).await;
                    backoff = (backoff * 2).min(Duration::from_secs(4));
                    continue;
                }
                return Err(KubeGuardError::Timeout(format!(
                    "{operation_name} timed out after {}ms",
                    timeout.as_millis()
                )));
            }
        }
    }
}
