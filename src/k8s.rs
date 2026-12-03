use std::path::Path;

use kube::{Client, Config};
use serde::Serialize;

use crate::error::Result;

const IN_CLUSTER_TOKEN_PATH: &str = "/var/run/secrets/kubernetes.io/serviceaccount/token";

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

    let config = Config::infer().await?;
    let default_namespace = config.default_namespace.clone();
    let client = Client::try_from(config)?;
    let version = client.apiserver_version().await?;

    let info = ClusterConnectionInfo {
        mode,
        git_version: version.git_version,
        platform: version.platform,
        default_namespace,
    };

    Ok((client, info))
}
