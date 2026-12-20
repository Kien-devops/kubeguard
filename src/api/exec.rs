use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use futures::{SinkExt, StreamExt};
use k8s_openapi::api::core::v1::Pod;
use kube::{
    api::{AttachParams, TerminalSize},
    Api,
};
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{
    api::{mutations::record_audit, AppState},
    mutations::guard_mutation,
};

#[derive(Debug, Deserialize)]
pub struct ExecQuery {
    pub container: Option<String>,
    pub shell: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum ClientExecMsg {
    Input { data: String },
    Resize { cols: u16, rows: u16 },
}

const ALLOWED_SHELLS: &[&str] = &["/bin/sh", "/bin/bash", "/bin/ash", "sh", "bash"];

fn sanitize_shell(raw: Option<&str>) -> Result<String, (StatusCode, String)> {
    let sh = raw.map(str::trim).filter(|s| !s.is_empty()).unwrap_or("/bin/sh");
    if ALLOWED_SHELLS.contains(&sh) {
        Ok(sh.to_string())
    } else {
        Err((
            StatusCode::BAD_REQUEST,
            format!("Shell '{sh}' is not in allowlist ({})", ALLOWED_SHELLS.join(", ")),
        ))
    }
}

pub async fn api_pod_exec_ws(
    State(state): State<AppState>,
    Path((namespace, name)): Path<(String, String)>,
    Query(query): Query<ExecQuery>,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    let policy = state.mutation_policy.read().await.clone();
    if let Err((code, msg)) = guard_mutation(&policy, "Pod", Some(&namespace), false, false) {
        return (code, Json(serde_json::json!({ "error": msg }))).into_response();
    }
    if !policy.exec_enabled {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Web Pod Exec is disabled" })),
        )
            .into_response();
    }

    let shell = match sanitize_shell(query.shell.as_deref()) {
        Ok(s) => s,
        Err((code, msg)) => return (code, Json(serde_json::json!({ "error": msg }))).into_response(),
    };

    let Some(client) = state.k8s_client.read().await.clone() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({ "error": "Kubernetes client is not connected" })),
        )
            .into_response();
    };

    let container = query.container.clone();
    let state_clone = state.clone();
    ws.on_upgrade(move |socket| {
        handle_exec_socket(state_clone, client, socket, namespace, name, container, shell)
    })
    .into_response()
}

async fn handle_exec_socket(
    state: AppState,
    client: kube::Client,
    socket: WebSocket,
    namespace: String,
    pod_name: String,
    container: Option<String>,
    shell: String,
) {
    let (mut ws_tx, mut ws_rx) = socket.split();

    let mut ap = AttachParams::interactive_tty()
        .stdin(true)
        .stdout(true)
        .stderr(false)
        .tty(true);
    if let Some(c) = container.as_deref().filter(|s| !s.trim().is_empty()) {
        ap = ap.container(c);
    }

    let pods: Api<Pod> = Api::namespaced(client, &namespace);
    let mut attached = match pods.exec(&pod_name, vec![shell.clone()], &ap).await {
        Ok(proc) => proc,
        Err(err) => {
            let _ = ws_tx
                .send(Message::Text(format!(
                    "\r\n[kubeguard] exec failed: {err}\r\n"
                )))
                .await;
            let _ = ws_tx.close().await;
            return;
        }
    };

    record_audit(
        &state,
        "Exec",
        "Pod",
        Some(&namespace),
        &pod_name,
        false,
        "ok",
        format!(
            "Opened exec shell ({shell}) on Pod {namespace}/{pod_name}{}",
            container
                .as_deref()
                .map(|c| format!(" container={c}"))
                .unwrap_or_default()
        ),
        None,
    )
    .await;

    let Some(mut stdin) = attached.stdin() else {
        let _ = ws_tx.close().await;
        return;
    };
    let Some(mut stdout) = attached.stdout() else {
        let _ = ws_tx.close().await;
        return;
    };
    let mut term_size_tx = attached.terminal_size();

    let stdout_task = tokio::spawn(async move {
        let mut buf = [0u8; 4096];
        loop {
            match stdout.read(&mut buf).await {
                Ok(0) => break,
                Ok(n) => {
                    let text = String::from_utf8_lossy(&buf[..n]).into_owned();
                    if ws_tx.send(Message::Text(text)).await.is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        let _ = ws_tx.close().await;
    });

    while let Some(msg) = ws_rx.next().await {
        match msg {
            Ok(Message::Text(text)) => {
                if let Ok(ctrl) = serde_json::from_str::<ClientExecMsg>(&text) {
                    match ctrl {
                        ClientExecMsg::Input { data } => {
                            if stdin.write_all(data.as_bytes()).await.is_err() {
                                break;
                            }
                            let _ = stdin.flush().await;
                        }
                        ClientExecMsg::Resize { cols, rows } => {
                            if let Some(tx) = term_size_tx.as_mut() {
                                let _ = tx
                                    .try_send(TerminalSize {
                                        width: cols.max(10),
                                        height: rows.max(4),
                                    });
                            }
                        }
                    }
                } else {
                    if stdin.write_all(text.as_bytes()).await.is_err() {
                        break;
                    }
                    let _ = stdin.flush().await;
                }
            }
            Ok(Message::Binary(bytes)) => {
                if stdin.write_all(&bytes).await.is_err() {
                    break;
                }
                let _ = stdin.flush().await;
            }
            Ok(Message::Close(_)) | Err(_) => break,
            Ok(_) => {}
        }
    }

    stdout_task.abort();
    drop(stdin);
    let _ = attached.join().await;
}
