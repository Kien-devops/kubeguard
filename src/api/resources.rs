use axum::{
    extract::{Query, State},
    http::{header, HeaderValue, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::Deserialize;

use crate::api::{paginate_slice, AppState};

#[derive(Debug, Default, Deserialize)]
pub struct ResourcesQuery {
    pub offset: Option<usize>,
    pub limit: Option<usize>,
}

pub async fn api_resources(
    State(state): State<AppState>,
    Query(query): Query<ResourcesQuery>,
) -> impl IntoResponse {
    let snap = state.snapshot.read().await.clone();

    if query.offset.is_some() || query.limit.is_some() {
        let mut bounded = (*snap).clone();
        let (nodes, _) = paginate_slice(&bounded.nodes, query.offset, query.limit, 200);
        let (pods, _) = paginate_slice(&bounded.pods, query.offset, query.limit, 200);
        let (workloads, _) = paginate_slice(&bounded.workloads, query.offset, query.limit, 200);
        let (services, _) = paginate_slice(&bounded.services, query.offset, query.limit, 200);
        let (ingresses, _) = paginate_slice(&bounded.ingresses, query.offset, query.limit, 200);
        let (pvcs, _) = paginate_slice(&bounded.pvcs, query.offset, query.limit, 200);
        bounded.nodes = nodes;
        bounded.pods = pods;
        bounded.workloads = workloads;
        bounded.services = services;
        bounded.ingresses = ingresses;
        bounded.pvcs = pvcs;
        return match serde_json::to_vec(&bounded) {
            Ok(bytes) => (
                StatusCode::OK,
                [(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/json"),
                )],
                bytes,
            )
                .into_response(),
            Err(err) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": err.to_string() })),
            )
                .into_response(),
        };
    }

    match serde_json::to_vec(&*snap) {
        Ok(bytes) => (
            StatusCode::OK,
            [(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            )],
            bytes,
        )
            .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

pub async fn api_topology(State(state): State<AppState>) -> impl IntoResponse {
    let snap = state.snapshot.read().await;
    Json(snap.topology.clone())
}

pub async fn api_hygiene(State(state): State<AppState>) -> impl IntoResponse {
    let snap = state.snapshot.read().await;
    Json(serde_json::json!({
        "healthScore": snap.health_score,
        "findings": snap.hygiene,
    }))
}

pub async fn api_metrics_history(State(state): State<AppState>) -> impl IntoResponse {
    let history = state.metrics_history.read().await.snapshot();
    Json(history)
}

#[derive(Debug, Deserialize)]
pub struct ResourceYamlQuery {
    pub kind: String,
    pub namespace: Option<String>,
    pub name: String,
}

fn strip_managed_fields(mut value: serde_json::Value) -> serde_json::Value {
    if let Some(meta) = value.get_mut("metadata").and_then(|m| m.as_object_mut()) {
        meta.remove("managedFields");
    }
    value
}

/// Read-only live YAML manifest endpoint. Strictly forbids Secret inspection (Zero-Trust).
pub async fn api_resource_yaml(
    State(state): State<AppState>,
    Query(query): Query<ResourceYamlQuery>,
) -> impl IntoResponse {
    use k8s_openapi::api::{
        apps::v1::{DaemonSet, Deployment, ReplicaSet, StatefulSet},
        batch::v1::Job,
        core::v1::{ConfigMap, Node, PersistentVolumeClaim, Pod, Service},
        networking::v1::Ingress,
    };
    use kube::Api;

    let kind = query.kind.trim();
    let name = query.name.trim();
    if name.is_empty() || kind.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "kind and name are required" })),
        )
            .into_response();
    }

    if kind.eq_ignore_ascii_case("secret") {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Secrets cannot be inspected via KubeGuard YAML viewer" })),
        )
            .into_response();
    }

    let Some(client) = state.k8s_client.read().await.clone() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({ "error": "Kubernetes client is not connected" })),
        )
            .into_response();
    };

    let ns = query
        .namespace
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("default");

    let fetched: Result<serde_json::Value, String> = match kind {
        "Pod" => Api::<Pod>::namespaced(client, ns)
            .get(name)
            .await
            .map_err(|e| e.to_string())
            .and_then(|o| serde_json::to_value(o).map_err(|e| e.to_string())),
        "Deployment" => Api::<Deployment>::namespaced(client, ns)
            .get(name)
            .await
            .map_err(|e| e.to_string())
            .and_then(|o| serde_json::to_value(o).map_err(|e| e.to_string())),
        "StatefulSet" => Api::<StatefulSet>::namespaced(client, ns)
            .get(name)
            .await
            .map_err(|e| e.to_string())
            .and_then(|o| serde_json::to_value(o).map_err(|e| e.to_string())),
        "DaemonSet" => Api::<DaemonSet>::namespaced(client, ns)
            .get(name)
            .await
            .map_err(|e| e.to_string())
            .and_then(|o| serde_json::to_value(o).map_err(|e| e.to_string())),
        "ReplicaSet" => Api::<ReplicaSet>::namespaced(client, ns)
            .get(name)
            .await
            .map_err(|e| e.to_string())
            .and_then(|o| serde_json::to_value(o).map_err(|e| e.to_string())),
        "Job" => Api::<Job>::namespaced(client, ns)
            .get(name)
            .await
            .map_err(|e| e.to_string())
            .and_then(|o| serde_json::to_value(o).map_err(|e| e.to_string())),
        "Service" => Api::<Service>::namespaced(client, ns)
            .get(name)
            .await
            .map_err(|e| e.to_string())
            .and_then(|o| serde_json::to_value(o).map_err(|e| e.to_string())),
        "Ingress" => Api::<Ingress>::namespaced(client, ns)
            .get(name)
            .await
            .map_err(|e| e.to_string())
            .and_then(|o| serde_json::to_value(o).map_err(|e| e.to_string())),
        "PersistentVolumeClaim" => Api::<PersistentVolumeClaim>::namespaced(client, ns)
            .get(name)
            .await
            .map_err(|e| e.to_string())
            .and_then(|o| serde_json::to_value(o).map_err(|e| e.to_string())),
        "ConfigMap" => Api::<ConfigMap>::namespaced(client, ns)
            .get(name)
            .await
            .map_err(|e| e.to_string())
            .and_then(|o| serde_json::to_value(o).map_err(|e| e.to_string())),
        "Node" => Api::<Node>::all(client)
            .get(name)
            .await
            .map_err(|e| e.to_string())
            .and_then(|o| serde_json::to_value(o).map_err(|e| e.to_string())),
        other => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": format!("Unsupported resource kind: {other}") })),
            )
                .into_response();
        }
    };

    match fetched {
        Ok(val) => {
            let clean = strip_managed_fields(val);
            match serde_yaml::to_string(&clean) {
                Ok(yaml) => (
                    StatusCode::OK,
                    Json(serde_json::json!({
                        "kind": kind,
                        "namespace": if kind == "Node" { serde_json::Value::Null } else { serde_json::Value::String(ns.to_string()) },
                        "name": name,
                        "yaml": yaml,
                    })),
                )
                    .into_response(),
                Err(err) => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": err.to_string() })),
                )
                    .into_response(),
            }
        }
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": err })),
        )
            .into_response(),
    }
}
