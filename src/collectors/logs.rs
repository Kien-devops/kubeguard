use std::{collections::HashMap, sync::atomic::Ordering};

use futures::stream::{self, StreamExt};
use k8s_openapi::api::core::v1::Pod;
use kube::{api::LogParams, Api, Client};
use regex::Regex;

use crate::{
    crd::{ErrorComponent, ErrorEvent, ErrorSeverity, LogConfig},
    k8s::{retry_k8s, DEFAULT_K8S_REQUEST_TIMEOUT, DEFAULT_K8S_RETRIES},
    metrics::MetricsRegistry,
    models::{compute_fingerprint, make_error_id, ErrorRecord},
    validation::{truncate_utf8_bytes, MAX_LOG_SNIPPET_BYTES},
};

#[derive(Clone, Debug)]
pub struct ContainerLogTarget {
    pub container_name: String,
    pub is_init: bool,
    pub has_restarts: bool,
}

#[derive(Clone, Debug)]
pub struct LogFetchTask {
    pub error_index: Option<usize>,
    pub namespace: String,
    pub pod_name: String,
    pub containers: Vec<ContainerLogTarget>,
    pub is_control_plane: bool,
    pub pod_events: Vec<ErrorEvent>,
}

/// Strip common ANSI escape sequences from log output.
pub fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for next in chars.by_ref() {
                if next.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Filter log text to lines matching any configured regex, keeping up to `max_lines`.
pub fn extract_matching_log_lines(
    raw_logs: &str,
    patterns: &[Regex],
    max_lines: usize,
) -> Option<String> {
    if patterns.is_empty() || raw_logs.trim().is_empty() {
        return None;
    }

    let cleaned = strip_ansi(raw_logs);
    let matched: Vec<&str> = cleaned
        .lines()
        .filter(|line| patterns.iter().any(|re| re.is_match(line)))
        .collect();

    if matched.is_empty() {
        return None;
    }

    let start = matched.len().saturating_sub(max_lines);
    Some(truncate_utf8_bytes(
        &matched[start..].join("\n"),
        MAX_LOG_SNIPPET_BYTES,
    ))
}

async fn fetch_single_container_log(
    client: &Client,
    task: &LogFetchTask,
    target: &ContainerLogTarget,
    log_config: &LogConfig,
    patterns: &[Regex],
    metrics: &MetricsRegistry,
) -> Option<String> {
    let namespace = &task.namespace;
    let pod_name = &task.pod_name;
    let include_tail_fallback = task.error_index.is_some();
    let pods_api: Api<Pod> = Api::namespaced(client.clone(), namespace);
    let tail = Some(log_config.tail_lines.clamp(1, 2000));
    let label = if target.is_init {
        format!("init/{}", target.container_name)
    } else {
        target.container_name.clone()
    };

    let mut prev_tail_fallback: Option<String> = None;

    if target.has_restarts && log_config.fetch_previous_logs {
        let prev_params = LogParams {
            container: Some(target.container_name.clone()),
            previous: true,
            tail_lines: tail,
            ..Default::default()
        };
        metrics.log_scans_total.fetch_add(1, Ordering::Relaxed);
        metrics
            .k8s_api_requests_total
            .fetch_add(1, Ordering::Relaxed);
        match retry_k8s("pod_logs_previous", DEFAULT_K8S_REQUEST_TIMEOUT, 1, || {
            pods_api.logs(pod_name, &prev_params)
        })
        .await
        {
            Ok(prev_logs) => {
                if let Some(snippet) = extract_matching_log_lines(&prev_logs, patterns, 15) {
                    return Some(format!("[{label} --previous]\n{snippet}"));
                }
                if include_tail_fallback {
                    let cleaned = strip_ansi(&prev_logs);
                    let tail_prev: Vec<&str> = cleaned.lines().rev().take(12).collect();
                    if !tail_prev.is_empty() {
                        let ordered: Vec<&str> = tail_prev.into_iter().rev().collect();
                        prev_tail_fallback = Some(truncate_utf8_bytes(
                            &format!("[{label} --previous]\n{}", ordered.join("\n")),
                            MAX_LOG_SNIPPET_BYTES,
                        ));
                    }
                }
            }
            Err(_) => {
                metrics.k8s_api_errors_total.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    let curr_params = LogParams {
        container: Some(target.container_name.clone()),
        previous: false,
        tail_lines: tail,
        ..Default::default()
    };
    metrics.log_scans_total.fetch_add(1, Ordering::Relaxed);
    metrics
        .k8s_api_requests_total
        .fetch_add(1, Ordering::Relaxed);
    match retry_k8s(
        "pod_logs_current",
        DEFAULT_K8S_REQUEST_TIMEOUT,
        DEFAULT_K8S_RETRIES.min(1),
        || pods_api.logs(pod_name, &curr_params),
    )
    .await
    {
        Ok(curr_logs) => {
            if let Some(snippet) = extract_matching_log_lines(&curr_logs, patterns, 15) {
                return Some(format!("[{label}]\n{snippet}"));
            }
        }
        Err(_) => {
            metrics.k8s_api_errors_total.fetch_add(1, Ordering::Relaxed);
        }
    }

    prev_tail_fallback
}

type ContainerSnippet = (bool, String, String);
type GroupedLogSnippets = HashMap<usize, (LogFetchTask, Vec<ContainerSnippet>)>;

/// Fetch logs across all containers (including initContainers) for scheduled pod log tasks.
pub async fn execute_log_tasks(
    client: &Client,
    tasks: Vec<LogFetchTask>,
    log_config: &LogConfig,
    patterns: &[Regex],
    now: &str,
    errors: &mut Vec<ErrorRecord>,
    metrics: &MetricsRegistry,
) {
    let concurrency = log_config.concurrency.unwrap_or(8).clamp(1, 32) as usize;

    let expanded: Vec<(usize, ContainerLogTarget, LogFetchTask)> = tasks
        .into_iter()
        .enumerate()
        .flat_map(|(task_idx, task)| {
            let targets = task.containers.clone();
            targets
                .into_iter()
                .map(move |target| (task_idx, target, task.clone()))
        })
        .collect();

    let results: Vec<(usize, LogFetchTask, bool, String, Option<String>)> = stream::iter(expanded)
        .map(|(task_idx, target, task)| {
            let client = client.clone();
            let log_config = log_config.clone();
            let patterns = patterns.to_vec();
            let metrics = metrics.clone();
            async move {
                let snippet = fetch_single_container_log(
                    &client,
                    &task,
                    &target,
                    &log_config,
                    &patterns,
                    &metrics,
                )
                .await;
                (
                    task_idx,
                    task,
                    target.is_init,
                    target.container_name,
                    snippet,
                )
            }
        })
        .buffer_unordered(concurrency)
        .collect()
        .await;

    let mut grouped: GroupedLogSnippets = HashMap::new();
    for (task_idx, task, is_init, container_name, snippet_opt) in results {
        let entry = grouped
            .entry(task_idx)
            .or_insert_with(|| (task, Vec::new()));
        if let Some(snippet) = snippet_opt {
            entry.1.push((is_init, container_name, snippet));
        }
    }

    for (_, (task, mut snippets)) in grouped {
        if snippets.is_empty() {
            continue;
        }
        snippets.sort_by(|a, b| (!a.0).cmp(&!b.0).then_with(|| a.1.cmp(&b.1)));
        let ordered_texts: Vec<String> = snippets.into_iter().map(|(_, _, s)| s).collect();
        let combined = truncate_utf8_bytes(&ordered_texts.join("\n\n"), MAX_LOG_SNIPPET_BYTES);
        if let Some(idx) = task.error_index {
            if let Some(err) = errors.get_mut(idx) {
                err.log_snippet = Some(combined);
            }
        } else {
            let fp = compute_fingerprint(&["Pod", &task.namespace, &task.pod_name, "log-error"]);
            errors.push(ErrorRecord {
                id: make_error_id("pod", Some(&task.namespace), &task.pod_name, "log-error"),
                severity: ErrorSeverity::Warning,
                component: if task.is_control_plane {
                    ErrorComponent::ControlPlane
                } else {
                    ErrorComponent::Logs
                },
                namespace: Some(task.namespace.clone()),
                resource_kind: "Pod".to_string(),
                resource_name: task.pod_name.clone(),
                timestamp: now.to_string(),
                symptom: "Error pattern detected in container logs".to_string(),
                events: task.pod_events,
                log_snippet: Some(combined),
                suggested_commands: vec![format!(
                    "kubectl logs {} -n {} --all-containers --tail=200",
                    task.pod_name, task.namespace
                )],
                fingerprint: Some(fp),
                first_seen: None,
                last_seen: None,
                occurrences: None,
                resolved_at: None,
                status: None,
                confidence: Some(85),
                impact: Some("Application errors emitted in container logs".to_string()),
                evidence_refs: Vec::new(),
                related_resources: Vec::new(),
                recommended_actions: vec![
                    "Inspect full container logs and recent application deployments".to_string(),
                ],
                runbook_url: None,
            });
        }
    }
}
