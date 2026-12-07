use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[derive(Debug, Deserialize)]
pub struct JsonRpcRequest {
    pub jsonrpc: Option<String>,
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Serialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Value>,
}

fn tool_definitions() -> Value {
    json!({
        "tools": [
            {
                "name": "get_cluster_status",
                "description": "Get overall KubeGuard cluster health summary, node/pod/service/PVC counts, and active errors.",
                "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
            },
            {
                "name": "list_incidents",
                "description": "List grouped Kubernetes incidents with RCA confidence and severity.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "namespace": { "type": "string" },
                        "severity": { "type": "string" }
                    }
                }
            },
            {
                "name": "get_incident_rca",
                "description": "Fetch full deterministic RCA candidates, evidence, timeline, and suggested kubectl checks for an incident ID.",
                "inputSchema": {
                    "type": "object",
                    "properties": { "id": { "type": "string" } },
                    "required": ["id"]
                }
            },
            {
                "name": "get_hygiene_report",
                "description": "Get cluster health score (0-100) and orphaned/best-practice/security hygiene findings.",
                "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
            },
            {
                "name": "get_pod_logs",
                "description": "Fetch bounded, ANSI-stripped logs (current or --previous) for a Pod.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "namespace": { "type": "string" },
                        "pod": { "type": "string" },
                        "container": { "type": "string" },
                        "previous": { "type": "boolean" },
                        "tail": { "type": "integer" }
                    },
                    "required": ["namespace", "pod"]
                }
            }
        ]
    })
}

async fn call_kubeguard_api(
    client: &reqwest::Client,
    base_url: &str,
    token: Option<&str>,
    path: &str,
) -> Result<String, String> {
    let url = format!("{}{}", base_url.trim_end_matches('/'), path);
    let mut req = client.get(url);
    if let Some(tok) = token {
        req = req.bearer_auth(tok);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("Failed to reach KubeGuard API: {e}"))?;
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("KubeGuard API returned {status}: {body}"));
    }
    Ok(body)
}

/// Handle a single MCP JSON-RPC 2.0 request (returns `None` for notifications).
pub async fn handle_jsonrpc_request(
    req: JsonRpcRequest,
    client: &reqwest::Client,
    base_url: &str,
    token: Option<&str>,
) -> Option<JsonRpcResponse> {
    if req.method == "notifications/initialized" || req.id.is_none() {
        return None;
    }

    let result = match req.method.as_str() {
        "initialize" => Ok(json!({
            "protocolVersion": "2024-11-05",
            "capabilities": { "tools": {} },
            "serverInfo": {
                "name": "kubeguard-mcp",
                "version": env!("CARGO_PKG_VERSION")
            }
        })),
        "tools/list" => Ok(tool_definitions()),
        "tools/call" => {
            let name = req.params["name"].as_str().unwrap_or("");
            let args = &req.params["arguments"];
            let api_res = match name {
                "get_cluster_status" => {
                    call_kubeguard_api(client, base_url, token, "/api/status").await
                }
                "list_incidents" => {
                    let mut qs = Vec::new();
                    if let Some(ns) = args["namespace"].as_str().filter(|s| !s.is_empty()) {
                        qs.push(format!("namespace={ns}"));
                    }
                    if let Some(sev) = args["severity"].as_str().filter(|s| !s.is_empty()) {
                        qs.push(format!("severity={sev}"));
                    }
                    let path = if qs.is_empty() {
                        "/api/incidents".to_string()
                    } else {
                        format!("/api/incidents?{}", qs.join("&"))
                    };
                    call_kubeguard_api(client, base_url, token, &path).await
                }
                "get_incident_rca" => {
                    let id = args["id"].as_str().unwrap_or("");
                    call_kubeguard_api(client, base_url, token, &format!("/api/incidents/{id}"))
                        .await
                }
                "get_hygiene_report" => {
                    call_kubeguard_api(client, base_url, token, "/api/hygiene").await
                }
                "get_pod_logs" => {
                    let ns = args["namespace"].as_str().unwrap_or("default");
                    let pod = args["pod"].as_str().unwrap_or("");
                    let mut qs = Vec::new();
                    if let Some(c) = args["container"].as_str().filter(|s| !s.is_empty()) {
                        qs.push(format!("container={c}"));
                    }
                    if args["previous"].as_bool() == Some(true) {
                        qs.push("previous=true".to_string());
                    }
                    if let Some(tail) = args["tail"].as_i64() {
                        qs.push(format!("tail={tail}"));
                    }
                    let path = if qs.is_empty() {
                        format!("/api/pods/{ns}/{pod}/logs")
                    } else {
                        format!("/api/pods/{ns}/{pod}/logs?{}", qs.join("&"))
                    };
                    call_kubeguard_api(client, base_url, token, &path).await
                }
                other => Err(format!("Unknown tool '{other}'")),
            };

            match api_res {
                Ok(text) => Ok(json!({
                    "content": [{ "type": "text", "text": text }]
                })),
                Err(err) => Ok(json!({
                    "isError": true,
                    "content": [{ "type": "text", "text": err }]
                })),
            }
        }
        other => Err((
            -32601,
            format!("Method '{other}' not supported by kubeguard-mcp"),
        )),
    };

    Some(match result {
        Ok(res) => JsonRpcResponse {
            jsonrpc: "2.0",
            id: req.id,
            result: Some(res),
            error: None,
        },
        Err((code, msg)) => JsonRpcResponse {
            jsonrpc: "2.0",
            id: req.id,
            result: None,
            error: Some(json!({ "code": code, "message": msg })),
        },
    })
}

/// Run the read-only MCP stdio JSON-RPC 2.0 server (`kubeguard mcp`).
pub async fn run_stdio_server() -> Result<(), Box<dyn std::error::Error>> {
    let base_url = std::env::var("KUBEGUARD_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "http://127.0.0.1:8080".to_string());
    let token = std::env::var("KUBEGUARD_API_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()?;

    let stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut lines = BufReader::new(stdin).lines();

    while let Some(line) = lines.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: JsonRpcRequest = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(err) => {
                let err_resp = JsonRpcResponse {
                    jsonrpc: "2.0",
                    id: None,
                    result: None,
                    error: Some(
                        json!({ "code": -32700, "message": format!("Parse error: {err}") }),
                    ),
                };
                let mut bytes = serde_json::to_vec(&err_resp)?;
                bytes.push(b'\n');
                stdout.write_all(&bytes).await?;
                stdout.flush().await?;
                continue;
            }
        };

        if let Some(resp) = handle_jsonrpc_request(req, &client, &base_url, token.as_deref()).await
        {
            let mut bytes = serde_json::to_vec(&resp)?;
            bytes.push(b'\n');
            stdout.write_all(&bytes).await?;
            stdout.flush().await?;
        }
    }

    Ok(())
}
