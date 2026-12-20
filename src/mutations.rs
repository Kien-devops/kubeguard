use std::collections::{BTreeMap, HashSet, VecDeque};

use axum::http::StatusCode;
use chrono::Utc;
use kube::{
    api::{DeleteParams, DynamicObject, Patch, PatchParams},
    core::GroupVersionKind,
    discovery::ApiResource,
    Api, Client,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::models::{MutationPolicy, TopologyGraph};

pub const APPLY_FIELD_MANAGER: &str = "kubeguard-console";
const MAX_DIFF_LINES: usize = 240;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApplyResourceResult {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    pub name: String,
    pub action: String,
    pub dry_run: bool,
    pub diff: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_version: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BlastRadiusItem {
    pub id: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    pub name: String,
    pub relation: String,
    pub direction: String,
    pub depth: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BlastRadiusReport {
    pub target_id: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    pub name: String,
    pub impacted: Vec<BlastRadiusItem>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum QuickPatchOp {
    Scale {
        replicas: i32,
    },
    UpdateImage {
        container: String,
        image: String,
    },
    UpdateResources {
        container: String,
        #[serde(default)]
        cpu_request: Option<String>,
        #[serde(default)]
        cpu_limit: Option<String>,
        #[serde(default)]
        memory_request: Option<String>,
        #[serde(default)]
        memory_limit: Option<String>,
    },
    UpdateConfigMap {
        data: BTreeMap<String, String>,
    },
    RestartRollout,
}

/// Enforce KubeGuard's Zero-Trust mutation guardrails.
pub fn guard_mutation(
    policy: &MutationPolicy,
    kind: &str,
    namespace: Option<&str>,
    is_delete: bool,
    force_protected: bool,
) -> Result<(), (StatusCode, String)> {
    if kind.eq_ignore_ascii_case("secret") {
        return Err((
            StatusCode::FORBIDDEN,
            "Secrets are unconditionally blocked by KubeGuard Zero-Trust policy".to_string(),
        ));
    }

    if !policy.enabled {
        return Err((
            StatusCode::FORBIDDEN,
            "Cluster mutations are disabled. Set KUBEGUARD_MUTATIONS_ENABLED=true and apply deploy/rbac-admin.yaml to enable.".to_string(),
        ));
    }

    if !policy.effective_enabled {
        return Err((
            StatusCode::FORBIDDEN,
            "Cluster mutations require KUBEGUARD_API_TOKEN to be configured (or KUBEGUARD_ALLOW_UNAUTHENTICATED_MUTATIONS=true for local dev).".to_string(),
        ));
    }

    if kind.eq_ignore_ascii_case("namespace") && is_delete {
        if let Some(ns) = namespace {
            if is_protected_namespace(policy, ns) {
                return Err((
                    StatusCode::FORBIDDEN,
                    format!("Deleting protected namespace '{ns}' is strictly forbidden"),
                ));
            }
        }
    }

    if let Some(ns) = namespace {
        if is_protected_namespace(policy, ns) {
            if is_delete {
                return Err((
                    StatusCode::FORBIDDEN,
                    format!("Deleting resources inside protected namespace '{ns}' is strictly forbidden"),
                ));
            }
            if !force_protected {
                return Err((
                    StatusCode::FORBIDDEN,
                    format!(
                        "Mutating resources inside protected namespace '{ns}' requires forceProtected=true"
                    ),
                ));
            }
        }
    }

    Ok(())
}

pub fn is_protected_namespace(policy: &MutationPolicy, ns: &str) -> bool {
    let trimmed = ns.trim();
    policy
        .protected_namespaces
        .iter()
        .any(|p| p.eq_ignore_ascii_case(trimmed))
}

/// Static allowlist mapping Kubernetes Kind strings to `(ApiResource, is_namespaced)`.
pub fn resolve_api_resource(kind: &str) -> Result<(ApiResource, bool), String> {
    let (group, version, canonical_kind, plural, namespaced) = match kind.trim() {
        "Pod" | "pod" => ("", "v1", "Pod", "pods", true),
        "Deployment" | "deployment" => ("apps", "v1", "Deployment", "deployments", true),
        "StatefulSet" | "statefulset" => ("apps", "v1", "StatefulSet", "statefulsets", true),
        "DaemonSet" | "daemonset" => ("apps", "v1", "DaemonSet", "daemonsets", true),
        "ReplicaSet" | "replicaset" => ("apps", "v1", "ReplicaSet", "replicasets", true),
        "Job" | "job" => ("batch", "v1", "Job", "jobs", true),
        "CronJob" | "cronjob" => ("batch", "v1", "CronJob", "cronjobs", true),
        "Service" | "service" => ("", "v1", "Service", "services", true),
        "Ingress" | "ingress" => ("networking.k8s.io", "v1", "Ingress", "ingresses", true),
        "ConfigMap" | "configmap" => ("", "v1", "ConfigMap", "configmaps", true),
        "PersistentVolumeClaim" | "persistentvolumeclaim" | "PVC" | "pvc" => (
            "",
            "v1",
            "PersistentVolumeClaim",
            "persistentvolumeclaims",
            true,
        ),
        "Namespace" | "namespace" => ("", "v1", "Namespace", "namespaces", false),
        "HorizontalPodAutoscaler" | "horizontalpodautoscaler" | "HPA" | "hpa" => (
            "autoscaling",
            "v2",
            "HorizontalPodAutoscaler",
            "horizontalpodautoscalers",
            true,
        ),
        "Node" | "node" => ("", "v1", "Node", "nodes", false),
        other => {
            return Err(format!("Unsupported or disallowed resource kind: {other}"));
        }
    };

    let gvk = GroupVersionKind::gvk(group, version, canonical_kind);
    let mut ar = ApiResource::from_gvk(&gvk);
    ar.plural = plural.to_string();
    Ok((ar, namespaced))
}

/// Strip noisy runtime fields so diffs stay readable and meaningful.
pub fn normalize_for_diff(mut value: Value) -> Value {
    if let Some(obj) = value.as_object_mut() {
        obj.remove("status");
        if let Some(meta) = obj.get_mut("metadata").and_then(|m| m.as_object_mut()) {
            meta.remove("managedFields");
            meta.remove("resourceVersion");
            meta.remove("uid");
            meta.remove("generation");
            meta.remove("creationTimestamp");
            meta.remove("selfLink");
            if let Some(ann) = meta.get_mut("annotations").and_then(|a| a.as_object_mut()) {
                ann.remove("kubectl.kubernetes.io/last-applied-configuration");
            }
        }
    }
    value
}

/// Compute a deterministic unified-style line diff between two YAML/text strings.
pub fn compute_unified_diff(before: &str, after: &str) -> String {
    if before == after {
        return String::new();
    }

    let a: Vec<&str> = if before.is_empty() {
        Vec::new()
    } else {
        before.lines().collect()
    };
    let b: Vec<&str> = if after.is_empty() {
        Vec::new()
    } else {
        after.lines().collect()
    };

    let m = a.len();
    let n = b.len();

    // Guard LCS memory for very large manifests: fallback to simple line dump.
    let ops: Vec<(char, &str)> = if m.saturating_mul(n) > 250_000 {
        let mut out = Vec::with_capacity(m + n);
        for line in &a {
            out.push(('-', *line));
        }
        for line in &b {
            out.push(('+', *line));
        }
        out
    } else {
        let mut dp = vec![vec![0u32; n + 1]; m + 1];
        for i in (0..m).rev() {
            for j in (0..n).rev() {
                if a[i] == b[j] {
                    dp[i][j] = dp[i + 1][j + 1] + 1;
                } else {
                    dp[i][j] = dp[i + 1][j].max(dp[i][j + 1]);
                }
            }
        }
        let mut out = Vec::new();
        let (mut i, mut j) = (0usize, 0usize);
        while i < m && j < n {
            if a[i] == b[j] {
                out.push((' ', a[i]));
                i += 1;
                j += 1;
            } else if dp[i + 1][j] >= dp[i][j + 1] {
                out.push(('-', a[i]));
                i += 1;
            } else {
                out.push(('+', b[j]));
                j += 1;
            }
        }
        while i < m {
            out.push(('-', a[i]));
            i += 1;
        }
        while j < n {
            out.push(('+', b[j]));
            j += 1;
        }
        out
    };

    let changed: Vec<usize> = ops
        .iter()
        .enumerate()
        .filter_map(|(idx, (tag, _))| if *tag != ' ' { Some(idx) } else { None })
        .collect();
    if changed.is_empty() {
        return String::new();
    }

    let mut include = vec![false; ops.len()];
    for idx in changed {
        let start = idx.saturating_sub(2);
        let end = (idx + 2).min(ops.len().saturating_sub(1));
        for flag in &mut include[start..=end] {
            *flag = true;
        }
    }

    let mut lines = Vec::new();
    let mut prev_included = false;
    for (idx, (tag, text)) in ops.iter().enumerate() {
        if include[idx] {
            if !prev_included && !lines.is_empty() {
                lines.push("@@ ... @@".to_string());
            }
            lines.push(format!("{tag} {text}"));
            prev_included = true;
            if lines.len() >= MAX_DIFF_LINES {
                lines.push("... (diff truncated)".to_string());
                break;
            }
        } else {
            prev_included = false;
        }
    }

    lines.join("\n")
}

fn dynamic_api(client: &Client, ar: &ApiResource, namespaced: bool, ns: &str) -> Api<DynamicObject> {
    if namespaced {
        Api::namespaced_with(client.clone(), ns, ar)
    } else {
        Api::all_with(client.clone(), ar)
    }
}

/// Apply one or more YAML documents using Server-Side Apply with optional dry-run and diff.
pub async fn apply_yaml_documents(
    client: &Client,
    policy: &MutationPolicy,
    raw_yaml: &str,
    default_ns: Option<&str>,
    dry_run: bool,
    force_protected: bool,
) -> Result<Vec<ApplyResourceResult>, (StatusCode, String)> {
    let mut docs: Vec<Value> = Vec::new();
    for doc in serde_yaml::Deserializer::from_str(raw_yaml) {
        let val = Value::deserialize(doc)
            .map_err(|e| (StatusCode::BAD_REQUEST, format!("Invalid YAML: {e}")))?;
        if val.is_null() {
            continue;
        }
        docs.push(val);
    }

    if docs.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "No YAML resource documents found".to_string(),
        ));
    }

    let mut results = Vec::with_capacity(docs.len());
    for mut doc in docs {
        let kind = doc
            .get("kind")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                (
                    StatusCode::BAD_REQUEST,
                    "Each YAML document must define 'kind'".to_string(),
                )
            })?
            .to_string();

        let name = doc
            .pointer("/metadata/name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                (
                    StatusCode::BAD_REQUEST,
                    format!("{kind} manifest must define 'metadata.name'"),
                )
            })?
            .to_string();

        let (ar, namespaced) =
            resolve_api_resource(&kind).map_err(|e| (StatusCode::BAD_REQUEST, e))?;

        let ns_opt = if namespaced {
            let doc_ns = doc
                .pointer("/metadata/namespace")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let resolved = doc_ns
                .or_else(|| default_ns.map(str::trim).filter(|s| !s.is_empty()))
                .unwrap_or("default")
                .to_string();
            if doc_ns.is_none() {
                if let Some(meta) = doc.get_mut("metadata").and_then(|m| m.as_object_mut()) {
                    meta.insert("namespace".to_string(), Value::String(resolved.clone()));
                }
            }
            Some(resolved)
        } else {
            None
        };

        let target_ns_for_guard = if kind.eq_ignore_ascii_case("namespace") {
            Some(name.as_str())
        } else {
            ns_opt.as_deref()
        };
        guard_mutation(policy, &kind, target_ns_for_guard, false, force_protected)?;

        let api = dynamic_api(client, &ar, namespaced, ns_opt.as_deref().unwrap_or("default"));
        let existing = api.get_opt(&name).await.map_err(|e| {
            (
                StatusCode::BAD_GATEWAY,
                format!("Failed to fetch existing {kind}/{name}: {e}"),
            )
        })?;

        let action = if existing.is_some() {
            "Updated".to_string()
        } else {
            "Created".to_string()
        };
        let before_yaml = match existing {
            Some(obj) => {
                let v = serde_json::to_value(obj).unwrap_or(Value::Null);
                serde_yaml::to_string(&normalize_for_diff(v)).unwrap_or_default()
            }
            None => String::new(),
        };

        let mut pp = PatchParams::apply(APPLY_FIELD_MANAGER).force();
        if dry_run {
            pp = pp.dry_run();
        }
        let applied = api
            .patch(&name, &pp, &Patch::Apply(&doc))
            .await
            .map_err(|e| {
                (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!("Server-side apply failed for {kind}/{name}: {e}"),
                )
            })?;

        let after_val = serde_json::to_value(&applied).unwrap_or(Value::Null);
        let rv = applied.metadata.resource_version.clone();
        let after_yaml = serde_yaml::to_string(&normalize_for_diff(after_val)).unwrap_or_default();
        let diff = compute_unified_diff(&before_yaml, &after_yaml);

        results.push(ApplyResourceResult {
            kind: ar.kind,
            namespace: ns_opt,
            name,
            action,
            dry_run,
            diff,
            resource_version: rv,
        });
    }

    Ok(results)
}

/// Replace an existing resource from YAML with optimistic concurrency via `resourceVersion`.
pub async fn replace_resource_yaml(
    client: &Client,
    policy: &MutationPolicy,
    kind: &str,
    namespace: Option<&str>,
    name: &str,
    raw_yaml: &str,
    expected_rv: Option<&str>,
    dry_run: bool,
    force_protected: bool,
) -> Result<ApplyResourceResult, (StatusCode, String)> {
    let target_ns_for_guard = if kind.eq_ignore_ascii_case("namespace") {
        Some(name)
    } else {
        namespace
    };
    guard_mutation(policy, kind, target_ns_for_guard, false, force_protected)?;

    let (ar, namespaced) = resolve_api_resource(kind).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let ns = namespace
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("default");

    let mut doc: Value = serde_yaml::from_str(raw_yaml)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("Invalid YAML: {e}")))?;
    let api = dynamic_api(client, &ar, namespaced, ns);

    let existing = api.get(name).await.map_err(|e| {
        (
            StatusCode::BAD_GATEWAY,
            format!("Failed to fetch {kind}/{name}: {e}"),
        )
    })?;
    let current_rv = existing.metadata.resource_version.clone();
    if let (Some(exp), Some(cur)) = (expected_rv, current_rv.as_deref()) {
        if !exp.is_empty() && exp != cur {
            return Err((
                StatusCode::CONFLICT,
                format!("Resource version conflict for {kind}/{name} (expected {exp}, current {cur})"),
            ));
        }
    }

    let before_yaml = serde_yaml::to_string(&normalize_for_diff(
        serde_json::to_value(&existing).unwrap_or(Value::Null),
    ))
    .unwrap_or_default();

    // Ensure metadata identity stays pinned to the route target.
    if let Some(meta) = doc.get_mut("metadata").and_then(|m| m.as_object_mut()) {
        meta.insert("name".to_string(), Value::String(name.to_string()));
        if namespaced {
            meta.insert("namespace".to_string(), Value::String(ns.to_string()));
        }
        if let Some(cur) = current_rv.as_deref() {
            meta.insert("resourceVersion".to_string(), Value::String(cur.to_string()));
        }
    }

    let parsed: DynamicObject = serde_json::from_value(doc).map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            format!("Manifest could not be decoded as Kubernetes object: {e}"),
        )
    })?;
    let mut pp = kube::api::PostParams {
        field_manager: Some(APPLY_FIELD_MANAGER.to_string()),
        ..Default::default()
    };
    if dry_run {
        pp.dry_run = true;
    }

    let updated = api.replace(name, &pp, &parsed).await.map_err(|e| {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("Replace failed for {kind}/{name}: {e}"),
        )
    })?;

    let rv = updated.metadata.resource_version.clone();
    let after_yaml = serde_yaml::to_string(&normalize_for_diff(
        serde_json::to_value(&updated).unwrap_or(Value::Null),
    ))
    .unwrap_or_default();

    Ok(ApplyResourceResult {
        kind: ar.kind,
        namespace: if namespaced {
            Some(ns.to_string())
        } else {
            None
        },
        name: name.to_string(),
        action: "Updated".to_string(),
        dry_run,
        diff: compute_unified_diff(&before_yaml, &after_yaml),
        resource_version: rv,
    })
}

/// Delete an allowed Kubernetes resource.
pub async fn delete_resource(
    client: &Client,
    policy: &MutationPolicy,
    kind: &str,
    namespace: Option<&str>,
    name: &str,
    grace_period_seconds: Option<u32>,
) -> Result<String, (StatusCode, String)> {
    let target_ns_for_guard = if kind.eq_ignore_ascii_case("namespace") {
        Some(name)
    } else {
        namespace
    };
    guard_mutation(policy, kind, target_ns_for_guard, true, false)?;

    let (ar, namespaced) = resolve_api_resource(kind).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    if ar.kind == "Node" {
        return Err((
            StatusCode::FORBIDDEN,
            "Deleting Nodes via KubeGuard is disabled for safety".to_string(),
        ));
    }

    let ns = namespace
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("default");
    let api = dynamic_api(client, &ar, namespaced, ns);
    let dp = DeleteParams {
        grace_period_seconds,
        ..Default::default()
    };

    api.delete(name, &dp).await.map_err(|e| {
        (
            StatusCode::BAD_GATEWAY,
            format!("Delete failed for {kind}/{name}: {e}"),
        )
    })?;

    Ok(if namespaced {
        format!("Deleted {}/{}/{}", ar.kind, ns, name)
    } else {
        format!("Deleted {}/{}", ar.kind, name)
    })
}

/// Typed quick-patch operations (Scale, UpdateImage, UpdateResources, UpdateConfigMap, RestartRollout).
pub async fn quick_patch_resource(
    client: &Client,
    policy: &MutationPolicy,
    kind: &str,
    namespace: Option<&str>,
    name: &str,
    op: QuickPatchOp,
    dry_run: bool,
    force_protected: bool,
) -> Result<ApplyResourceResult, (StatusCode, String)> {
    guard_mutation(policy, kind, namespace, false, force_protected)?;
    let (ar, namespaced) = resolve_api_resource(kind).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let ns = namespace
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("default");
    let api = dynamic_api(client, &ar, namespaced, ns);

    let existing = api.get(name).await.map_err(|e| {
        (
            StatusCode::BAD_GATEWAY,
            format!("Failed to fetch {kind}/{name}: {e}"),
        )
    })?;
    let before_yaml = serde_yaml::to_string(&normalize_for_diff(
        serde_json::to_value(&existing).unwrap_or(Value::Null),
    ))
    .unwrap_or_default();

    let patch_body: Value = match op {
        QuickPatchOp::Scale { replicas } => {
            if !matches!(ar.kind.as_str(), "Deployment" | "StatefulSet") {
                return Err((
                    StatusCode::BAD_REQUEST,
                    format!("Scale is only supported for Deployment/StatefulSet (got {})", ar.kind),
                ));
            }
            if !(0..=100).contains(&replicas) {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "replicas must be between 0 and 100".to_string(),
                ));
            }
            json!({ "spec": { "replicas": replicas } })
        }
        QuickPatchOp::UpdateImage { container, image } => {
            if image.trim().is_empty() || container.trim().is_empty() {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "container and image are required".to_string(),
                ));
            }
            json!({
                "spec": {
                    "template": {
                        "spec": {
                            "containers": [{ "name": container, "image": image }]
                        }
                    }
                }
            })
        }
        QuickPatchOp::UpdateResources {
            container,
            cpu_request,
            cpu_limit,
            memory_request,
            memory_limit,
        } => {
            if container.trim().is_empty() {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "container name is required".to_string(),
                ));
            }
            let mut requests = serde_json::Map::new();
            let mut limits = serde_json::Map::new();
            if let Some(v) = cpu_request.filter(|s| !s.trim().is_empty()) {
                requests.insert("cpu".to_string(), Value::String(v));
            }
            if let Some(v) = memory_request.filter(|s| !s.trim().is_empty()) {
                requests.insert("memory".to_string(), Value::String(v));
            }
            if let Some(v) = cpu_limit.filter(|s| !s.trim().is_empty()) {
                limits.insert("cpu".to_string(), Value::String(v));
            }
            if let Some(v) = memory_limit.filter(|s| !s.trim().is_empty()) {
                limits.insert("memory".to_string(), Value::String(v));
            }
            json!({
                "spec": {
                    "template": {
                        "spec": {
                            "containers": [{
                                "name": container,
                                "resources": {
                                    "requests": requests,
                                    "limits": limits,
                                }
                            }]
                        }
                    }
                }
            })
        }
        QuickPatchOp::UpdateConfigMap { data } => {
            if ar.kind != "ConfigMap" {
                return Err((
                    StatusCode::BAD_REQUEST,
                    format!("UpdateConfigMap only supports ConfigMap (got {})", ar.kind),
                ));
            }
            json!({ "data": data })
        }
        QuickPatchOp::RestartRollout => {
            if !matches!(ar.kind.as_str(), "Deployment" | "StatefulSet" | "DaemonSet") {
                return Err((
                    StatusCode::BAD_REQUEST,
                    format!("RestartRollout only supports Deployment/StatefulSet/DaemonSet (got {})", ar.kind),
                ));
            }
            json!({
                "spec": {
                    "template": {
                        "metadata": {
                            "annotations": {
                                "kubectl.kubernetes.io/restartedAt": Utc::now().to_rfc3339()
                            }
                        }
                    }
                }
            })
        }
    };

    let mut pp = PatchParams {
        field_manager: Some(APPLY_FIELD_MANAGER.to_string()),
        ..Default::default()
    };
    if dry_run {
        pp = pp.dry_run();
    }
    let updated = api
        .patch(name, &pp, &Patch::Strategic(&patch_body))
        .await
        .map_err(|e| {
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("Quick patch failed for {kind}/{name}: {e}"),
            )
        })?;

    let rv = updated.metadata.resource_version.clone();
    let after_yaml = serde_yaml::to_string(&normalize_for_diff(
        serde_json::to_value(&updated).unwrap_or(Value::Null),
    ))
    .unwrap_or_default();

    Ok(ApplyResourceResult {
        kind: ar.kind,
        namespace: if namespaced {
            Some(ns.to_string())
        } else {
            None
        },
        name: name.to_string(),
        action: "Patched".to_string(),
        dry_run,
        diff: compute_unified_diff(&before_yaml, &after_yaml),
        resource_version: rv,
    })
}

/// Traverse the cluster topology graph (up to depth 2) to estimate blast radius before delete/edit.
pub fn compute_blast_radius(
    topology: &TopologyGraph,
    kind: &str,
    namespace: Option<&str>,
    name: &str,
) -> BlastRadiusReport {
    let target_id = match namespace.filter(|s| !s.trim().is_empty()) {
        Some(ns) => format!("{kind}:{ns}/{name}"),
        None => format!("{kind}:{name}"),
    };

    let node_map: BTreeMap<&str, _> = topology.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut visited: HashSet<String> = HashSet::new();
    visited.insert(target_id.clone());

    let mut queue: VecDeque<(String, usize)> = VecDeque::new();
    queue.push_back((target_id.clone(), 0));
    let mut impacted: Vec<BlastRadiusItem> = Vec::new();

    while let Some((cur, depth)) = queue.pop_front() {
        if depth >= 2 {
            continue;
        }
        for edge in &topology.edges {
            let (neighbor, direction) = if edge.from == cur {
                (&edge.to, "downstream")
            } else if edge.to == cur {
                (&edge.from, "upstream")
            } else {
                continue;
            };
            if visited.insert(neighbor.clone()) {
                if let Some(node) = node_map.get(neighbor.as_str()) {
                    impacted.push(BlastRadiusItem {
                        id: node.id.clone(),
                        kind: node.kind.clone(),
                        namespace: node.namespace.clone(),
                        name: node.name.clone(),
                        relation: edge.relation.clone(),
                        direction: direction.to_string(),
                        depth: depth + 1,
                    });
                }
                queue.push_back((neighbor.clone(), depth + 1));
            }
        }
    }

    let mut warnings = Vec::new();
    let ingress_count = impacted.iter().filter(|i| i.kind == "Ingress").count();
    let svc_count = impacted.iter().filter(|i| i.kind == "Service").count();
    let pod_count = impacted.iter().filter(|i| i.kind == "Pod").count();
    if ingress_count > 0 {
        warnings.push(format!(
            "{ingress_count} Ingress route(s) depend on this resource and may return 502/503."
        ));
    }
    if svc_count > 0 {
        warnings.push(format!(
            "{svc_count} Service(s) are connected and may lose endpoints."
        ));
    }
    if pod_count > 0 {
        warnings.push(format!(
            "{pod_count} Pod(s) are directly or indirectly linked."
        ));
    }

    BlastRadiusReport {
        target_id,
        kind: kind.to_string(),
        namespace: namespace.map(str::to_string),
        name: name.to_string(),
        impacted,
        warnings,
    }
}
