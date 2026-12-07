use std::{convert::Infallible, sync::atomic::Ordering, time::Duration};

use axum::{
    extract::{Query, State},
    http::{HeaderMap, HeaderValue, StatusCode},
    response::{
        sse::{Event as SseEvent, KeepAlive, Sse},
        IntoResponse,
    },
    Json,
};
use futures::stream::{self, Stream};
use k8s_openapi::api::core::v1::Event as K8sEvent;
use kube::{api::ListParams, Api};
use serde::Deserialize;
use tokio::sync::broadcast;

use crate::{
    api::{paginate_slice, AppState},
    crd::ErrorEvent,
    k8s::{retry_k8s, DEFAULT_K8S_REQUEST_TIMEOUT, DEFAULT_K8S_RETRIES},
    metrics::MetricsRegistry,
    validation::is_valid_selector_value,
};

#[derive(Debug, Default, Deserialize)]
pub struct EventsQuery {
    pub kind: Option<String>,
    pub namespace: Option<String>,
    pub name: Option<String>,
    pub offset: Option<usize>,
    pub limit: Option<usize>,
}

#[derive(Debug, Default, Deserialize)]
pub struct TimelineQuery {
    pub namespace: Option<String>,
    pub offset: Option<usize>,
    pub limit: Option<usize>,
}

struct SseClientGuard {
    metrics: MetricsRegistry,
}

impl Drop for SseClientGuard {
    fn drop(&mut self) {
        self.metrics.sse_clients.fetch_sub(1, Ordering::Relaxed);
    }
}

pub async fn api_events_stream(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<SseEvent, Infallible>>> {
    let rx = state.updates_tx.subscribe();
    let snapshot_arc = state.snapshot.clone();
    let snapshot_json = state.snapshot_json.clone();
    let shutdown_rx = state.shutdown_rx.clone();
    state.metrics.sse_clients.fetch_add(1, Ordering::Relaxed);
    let guard = SseClientGuard {
        metrics: state.metrics.clone(),
    };

    let stream = stream::unfold(
        (true, snapshot_arc, snapshot_json, rx, guard, shutdown_rx),
        |(first, snap_arc, snap_json, mut rx, guard, mut shutdown_rx)| async move {
            if *shutdown_rx.borrow() {
                return None;
            }
            if first {
                let data = {
                    let guard = snap_json.read().await;
                    guard.1.as_ref().clone()
                };
                let event = SseEvent::default().event("snapshot").data(data);
                return Some((
                    Ok(event),
                    (false, snap_arc, snap_json, rx, guard, shutdown_rx),
                ));
            }

            loop {
                tokio::select! {
                    changed = shutdown_rx.changed() => {
                        if changed.is_err() || *shutdown_rx.borrow() {
                            return None;
                        }
                    }
                    recv_res = rx.recv() => {
                        match recv_res {
                            Ok(next_snap) => {
                                let cached = {
                                    let guard = snap_json.read().await;
                                    if std::sync::Arc::ptr_eq(&guard.0, &next_snap) {
                                        Some(guard.1.as_ref().clone())
                                    } else {
                                        None
                                    }
                                };
                                let data = cached.unwrap_or_else(|| {
                                    serde_json::to_string(&*next_snap)
                                        .unwrap_or_else(|_| "{}".to_string())
                                });
                                let event = SseEvent::default().event("snapshot").data(data);
                                return Some((
                                    Ok(event),
                                    (false, snap_arc, snap_json, rx, guard, shutdown_rx),
                                ));
                            }
                            Err(broadcast::error::RecvError::Lagged(_)) => {
                                let cached = {
                                    let guard = snap_json.read().await;
                                    guard.1.as_ref().clone()
                                };
                                let event = SseEvent::default().event("snapshot").data(cached);
                                return Some((
                                    Ok(event),
                                    (false, snap_arc, snap_json, rx, guard, shutdown_rx),
                                ));
                            }
                            Err(broadcast::error::RecvError::Closed) => return None,
                        }
                    }
                }
            }
        },
    );

    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

pub async fn api_resource_events(
    State(state): State<AppState>,
    Query(query): Query<EventsQuery>,
) -> impl IntoResponse {
    let mut selectors = Vec::new();
    if let Some(kind) = query.kind.as_deref().filter(|s| !s.is_empty()) {
        if !is_valid_selector_value(kind) {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Invalid 'kind' query parameter" })),
            )
                .into_response();
        }
        selectors.push(format!("involvedObject.kind={kind}"));
    }
    if let Some(name) = query.name.as_deref().filter(|s| !s.is_empty()) {
        if !is_valid_selector_value(name) {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Invalid 'name' query parameter" })),
            )
                .into_response();
        }
        selectors.push(format!("involvedObject.name={name}"));
    }
    if let Some(ns) = query
        .namespace
        .as_deref()
        .filter(|s| !s.is_empty() && *s != "cluster")
    {
        if !is_valid_selector_value(ns) {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Invalid 'namespace' query parameter" })),
            )
                .into_response();
        }
    }

    let client = match state.k8s_client.read().await.clone() {
        Some(c) => c,
        None => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(Vec::<ErrorEvent>::new()),
            )
                .into_response()
        }
    };

    let api: Api<K8sEvent> = match query.namespace.as_deref() {
        Some(ns) if !ns.is_empty() && ns != "cluster" => Api::namespaced(client, ns),
        _ => Api::all(client),
    };

    let lp = if selectors.is_empty() {
        ListParams::default()
    } else {
        ListParams::default().fields(&selectors.join(","))
    };

    state
        .metrics
        .k8s_api_requests_total
        .fetch_add(1, Ordering::Relaxed);
    match retry_k8s(
        "api_list_events",
        DEFAULT_K8S_REQUEST_TIMEOUT,
        DEFAULT_K8S_RETRIES,
        || api.list(&lp),
    )
    .await
    {
        Ok(list) => {
            let mut events: Vec<ErrorEvent> = list
                .items
                .into_iter()
                .map(|ev| ErrorEvent {
                    event_type: ev.type_,
                    reason: ev.reason.unwrap_or_else(|| "Unknown".to_string()),
                    message: ev.message.unwrap_or_default(),
                    count: ev.count,
                    last_seen: ev
                        .last_timestamp
                        .map(|t| t.0.to_rfc3339())
                        .or_else(|| ev.event_time.map(|t| t.0.to_rfc3339())),
                })
                .collect();
            events.sort_by(|a, b| b.last_seen.cmp(&a.last_seen));
            let (paged, total) = paginate_slice(&events, query.offset, query.limit, 50);
            let mut headers = HeaderMap::new();
            if let Ok(val) = HeaderValue::from_str(&total.to_string()) {
                headers.insert("X-Total-Count", val);
            }
            (StatusCode::OK, headers, Json(paged)).into_response()
        }
        Err(err) => {
            state
                .metrics
                .k8s_api_errors_total
                .fetch_add(1, Ordering::Relaxed);
            (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({ "error": err.to_string() })),
            )
                .into_response()
        }
    }
}

pub async fn api_timeline(
    State(state): State<AppState>,
    Query(query): Query<TimelineQuery>,
) -> impl IntoResponse {
    let snap = state.snapshot.read().await;
    let filtered: Vec<_> = snap
        .timeline
        .iter()
        .filter(|ev| {
            if let Some(ns) = query
                .namespace
                .as_deref()
                .filter(|s| !s.is_empty() && *s != "all")
            {
                return ev
                    .namespace
                    .as_deref()
                    .unwrap_or("cluster")
                    .eq_ignore_ascii_case(ns);
            }
            true
        })
        .cloned()
        .collect();
    let (paged, total) = paginate_slice(&filtered, query.offset, query.limit, 100);
    let mut headers = HeaderMap::new();
    if let Ok(val) = HeaderValue::from_str(&total.to_string()) {
        headers.insert("X-Total-Count", val);
    }
    (StatusCode::OK, headers, Json(paged))
}
