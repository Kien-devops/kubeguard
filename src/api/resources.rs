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
