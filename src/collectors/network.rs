use std::collections::{BTreeMap, HashMap, HashSet};

use k8s_openapi::api::{
    core::v1::{Endpoints, Service},
    discovery::v1::EndpointSlice,
    networking::v1::{Ingress, IngressBackend},
};
use kube::ResourceExt;

use crate::{
    collectors::{
        events::{lookup_events, EventKey},
        namespace_selected,
    },
    crd::{ErrorComponent, ErrorEvent, ErrorSeverity, EvidenceRef, ResourceHealthCount},
    models::{compute_fingerprint, make_error_id, ErrorRecord, IngressSummary, ServiceSummary},
};

pub struct NetworkInputs<'a> {
    pub services: &'a [Service],
    pub endpoint_slices: &'a [EndpointSlice],
    pub endpoints: &'a [Endpoints],
    pub endpoints_ok: bool,
    pub ingresses: &'a [Ingress],
    pub service_list_failed: bool,
}

fn check_ingress_backend(
    backend: &IngressBackend,
    ns: &str,
    service_list_failed: bool,
    service_ports: &HashMap<(String, String), HashSet<i32>>,
    service_names_by_ns: &HashMap<String, BTreeMap<String, HashSet<String>>>,
    backend_services: &mut Vec<String>,
    missing_backends: &mut Vec<String>,
) {
    let Some(svc_backend) = &backend.service else {
        return;
    };
    let target_svc = &svc_backend.name;
    if !backend_services.contains(target_svc) {
        backend_services.push(target_svc.clone());
    }
    let port_exists = match service_ports.get(&(ns.to_string(), target_svc.clone())) {
        None => {
            if !service_list_failed {
                let msg = format!("Service '{target_svc}' not found");
                if !missing_backends.contains(&msg) {
                    missing_backends.push(msg);
                }
            }
            return;
        }
        Some(ports) => {
            if let Some(p) = &svc_backend.port {
                if let Some(num) = p.number {
                    ports.contains(&num)
                } else if let Some(pname) = &p.name {
                    service_names_by_ns
                        .get(ns)
                        .and_then(|m| m.get(target_svc))
                        .map(|names| names.contains(pname))
                        .unwrap_or(false)
                } else {
                    true
                }
            } else {
                true
            }
        }
    };
    if !port_exists {
        let msg = format!("Service '{target_svc}' missing target port");
        if !missing_backends.contains(&msg) {
            missing_backends.push(msg);
        }
    }
}

pub fn collect_network(
    inputs: NetworkInputs<'_>,
    namespaces: &[String],
    event_index: &HashMap<EventKey, Vec<ErrorEvent>>,
    now: &str,
    errors: &mut Vec<ErrorRecord>,
) -> (
    Vec<ServiceSummary>,
    ResourceHealthCount,
    Vec<IngressSummary>,
) {
    let NetworkInputs {
        services,
        endpoint_slices,
        endpoints,
        endpoints_ok,
        ingresses,
        service_list_failed,
    } = inputs;

    let mut ready_ep_map: HashMap<(String, String), (HashSet<String>, Vec<String>)> =
        HashMap::new();

    if !endpoint_slices.is_empty() || endpoints.is_empty() {
        for slice in endpoint_slices {
            let ns = slice.namespace().unwrap_or_else(|| "default".to_string());
            let Some(svc_name) = slice
                .metadata
                .labels
                .as_ref()
                .and_then(|l| l.get("kubernetes.io/service-name"))
                .cloned()
            else {
                continue;
            };
            let entry = ready_ep_map
                .entry((ns, svc_name))
                .or_insert_with(|| (HashSet::new(), Vec::new()));
            for ep in &slice.endpoints {
                let is_ready = ep
                    .conditions
                    .as_ref()
                    .map(|c| c.ready.unwrap_or(true) && !c.terminating.unwrap_or(false))
                    .unwrap_or(true);
                if !is_ready {
                    continue;
                }
                for addr in &ep.addresses {
                    entry.0.insert(addr.clone());
                }
                if let Some(target) = ep.target_ref.as_ref() {
                    if target.kind.as_deref() == Some("Pod") {
                        if let Some(pod_name) = target.name.as_ref() {
                            if !entry.1.contains(pod_name) {
                                entry.1.push(pod_name.clone());
                            }
                        }
                    }
                }
            }
        }
    } else {
        for ep in endpoints {
            let ns = ep.namespace().unwrap_or_else(|| "default".to_string());
            let name = ep.name_any();
            let entry = ready_ep_map
                .entry((ns, name))
                .or_insert_with(|| (HashSet::new(), Vec::new()));
            for subset in ep.subsets.as_deref().unwrap_or(&[]) {
                for addr in subset.addresses.as_deref().unwrap_or(&[]) {
                    entry.0.insert(addr.ip.clone());
                    if let Some(target) = addr.target_ref.as_ref() {
                        if target.kind.as_deref() == Some("Pod") {
                            if let Some(pod_name) = target.name.as_ref() {
                                if !entry.1.contains(pod_name) {
                                    entry.1.push(pod_name.clone());
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let mut service_ports: HashMap<(String, String), HashSet<i32>> = HashMap::new();
    let mut service_names_by_ns: HashMap<String, BTreeMap<String, HashSet<String>>> =
        HashMap::new();

    let mut service_summaries = Vec::new();
    let mut services_health = ResourceHealthCount::default();

    for svc in services {
        let ns = svc.namespace().unwrap_or_else(|| "default".to_string());
        let name = svc.name_any();

        let mut port_nums = HashSet::new();
        let mut port_names = HashSet::new();
        if let Some(ports) = svc.spec.as_ref().and_then(|s| s.ports.as_ref()) {
            for p in ports {
                port_nums.insert(p.port);
                if let Some(pn) = &p.name {
                    port_names.insert(pn.clone());
                }
            }
        }
        service_ports.insert((ns.clone(), name.clone()), port_nums);
        service_names_by_ns
            .entry(ns.clone())
            .or_default()
            .insert(name.clone(), port_names);

        if !namespace_selected(&ns, namespaces) {
            continue;
        }

        let svc_type = svc
            .spec
            .as_ref()
            .and_then(|s| s.type_.clone())
            .unwrap_or_else(|| "ClusterIP".to_string());
        let has_selector = svc
            .spec
            .as_ref()
            .and_then(|s| s.selector.as_ref())
            .map(|m| !m.is_empty())
            .unwrap_or(false);
        let (ready_endpoints, target_pods) = ready_ep_map
            .get(&(ns.clone(), name.clone()))
            .map(|(addrs, pods)| (addrs.len(), pods.clone()))
            .unwrap_or((0, Vec::new()));
        let healthy =
            !endpoints_ok || !has_selector || svc_type == "ExternalName" || ready_endpoints > 0;

        if healthy {
            services_health.healthy += 1;
        } else {
            services_health.unhealthy += 1;
            let symptom =
                "Service has 0 Ready Endpoints (selector mismatch or Pods not Ready)".to_string();
            errors.push(ErrorRecord {
                id: make_error_id("svc", Some(&ns), &name, "no-endpoints"),
                severity: ErrorSeverity::Critical,
                component: ErrorComponent::Network,
                namespace: Some(ns.clone()),
                resource_kind: "Service".to_string(),
                resource_name: name.clone(),
                timestamp: now.to_string(),
                symptom: symptom.clone(),
                events: lookup_events(event_index, "Service", Some(&ns), &name),
                log_snippet: None,
                suggested_commands: vec![
                    format!("kubectl describe svc {name} -n {ns}"),
                    format!("kubectl get endpoints {name} -n {ns}"),
                ],
                fingerprint: Some(compute_fingerprint(&[
                    "Service",
                    &ns,
                    &name,
                    "no-endpoints",
                ])),
                first_seen: None,
                last_seen: None,
                occurrences: None,
                resolved_at: None,
                status: None,
                confidence: Some(92),
                impact: Some(
                    "Traffic routed to this Service has no ready backend pods".to_string(),
                ),
                evidence_refs: vec![EvidenceRef {
                    kind: "Endpoints".to_string(),
                    summary: "0 ready addresses".to_string(),
                    timestamp: Some(now.to_string()),
                }],
                related_resources: Vec::new(),
                recommended_actions: vec![format!(
                    "Verify Service selector matches Pod labels in namespace {ns}"
                )],
                runbook_url: None,
            });
        }

        service_summaries.push(ServiceSummary {
            namespace: ns,
            name,
            service_type: svc_type,
            cluster_ip: svc
                .spec
                .as_ref()
                .and_then(|s| s.cluster_ip.clone())
                .unwrap_or_else(|| "-".to_string()),
            ready_endpoints,
            healthy,
            target_pods,
        });
    }

    let mut ingress_summaries = Vec::new();
    for ing in ingresses {
        let ns = ing.namespace().unwrap_or_else(|| "default".to_string());
        if !namespace_selected(&ns, namespaces) {
            continue;
        }
        let name = ing.name_any();
        let mut hosts = Vec::new();
        let mut missing_backends = Vec::new();
        let mut backend_services = Vec::new();

        if let Some(spec) = ing.spec.as_ref() {
            if let Some(default_backend) = spec.default_backend.as_ref() {
                check_ingress_backend(
                    default_backend,
                    &ns,
                    service_list_failed,
                    &service_ports,
                    &service_names_by_ns,
                    &mut backend_services,
                    &mut missing_backends,
                );
            }
            if let Some(rules) = spec.rules.as_ref() {
                for rule in rules {
                    if let Some(h) = &rule.host {
                        hosts.push(h.clone());
                    }
                    if let Some(http) = &rule.http {
                        for path in &http.paths {
                            check_ingress_backend(
                                &path.backend,
                                &ns,
                                service_list_failed,
                                &service_ports,
                                &service_names_by_ns,
                                &mut backend_services,
                                &mut missing_backends,
                            );
                        }
                    }
                }
            }
        }

        let healthy = missing_backends.is_empty();
        let issue = if healthy {
            None
        } else {
            let msg = missing_backends.join("; ");
            errors.push(ErrorRecord {
                id: make_error_id("ing", Some(&ns), &name, "broken-backend"),
                severity: ErrorSeverity::Warning,
                component: ErrorComponent::Network,
                namespace: Some(ns.clone()),
                resource_kind: "Ingress".to_string(),
                resource_name: name.clone(),
                timestamp: now.to_string(),
                symptom: format!("Ingress backend invalid: {msg}"),
                events: lookup_events(event_index, "Ingress", Some(&ns), &name),
                log_snippet: None,
                suggested_commands: vec![
                    format!("kubectl describe ingress {name} -n {ns}"),
                    format!("kubectl get svc -n {ns}"),
                ],
                fingerprint: Some(compute_fingerprint(&[
                    "Ingress",
                    &ns,
                    &name,
                    "broken-backend",
                ])),
                first_seen: None,
                last_seen: None,
                occurrences: None,
                resolved_at: None,
                status: None,
                confidence: Some(90),
                impact: Some("Ingress routes point to a missing Service or port".to_string()),
                evidence_refs: vec![EvidenceRef {
                    kind: "IngressBackend".to_string(),
                    summary: msg.clone(),
                    timestamp: Some(now.to_string()),
                }],
                related_resources: Vec::new(),
                recommended_actions: vec![format!(
                    "Align Ingress {ns}/{name} backend service name and port"
                )],
                runbook_url: None,
            });
            Some(msg)
        };

        ingress_summaries.push(IngressSummary {
            namespace: ns,
            name,
            hosts,
            healthy,
            issue,
            backend_services,
            probe_status: None,
            probe_latency_ms: None,
            probe_ok: None,
        });
    }

    (service_summaries, services_health, ingress_summaries)
}

/// Best-effort bounded HTTP probe against each healthy Ingress's first backend Service
/// over in-cluster DNS (`http://<svc>.<ns>.svc.cluster.local:<port>/`).
/// Runs with a strict 2s timeout and bounded concurrency so slow/unreachable backends never block scans.
pub async fn probe_ingress_backends(ingresses: &mut [IngressSummary], services: &[Service]) {
    use futures::stream::{self, StreamExt};
    use std::time::{Duration, Instant};

    if ingresses.is_empty() {
        return;
    }

    let svc_ports: HashMap<(String, String), i32> = services
        .iter()
        .filter_map(|s| {
            let ns = s.namespace().unwrap_or_else(|| "default".to_string());
            let name = s.name_any();
            let port = s
                .spec
                .as_ref()
                .and_then(|sp| sp.ports.as_ref())
                .and_then(|ports| ports.first())
                .map(|p| p.port)?;
            Some(((ns, name), port))
        })
        .collect();

    let Ok(http) = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .redirect(reqwest::redirect::Policy::none())
        .build()
    else {
        return;
    };

    let targets: Vec<(usize, String)> = ingresses
        .iter()
        .enumerate()
        .take(16)
        .filter_map(|(idx, ing)| {
            if !ing.healthy {
                return None;
            }
            let svc_name = ing.backend_services.first()?;
            let port = svc_ports
                .get(&(ing.namespace.clone(), svc_name.clone()))
                .copied()
                .unwrap_or(80);
            let url = format!(
                "http://{}.{}.svc.cluster.local:{}/",
                svc_name, ing.namespace, port
            );
            Some((idx, url))
        })
        .collect();

    let results: Vec<(usize, Option<u16>, u64, bool)> = stream::iter(targets)
        .map(|(idx, url)| {
            let client = http.clone();
            async move {
                let started = Instant::now();
                match client.get(&url).send().await {
                    Ok(resp) => {
                        let code = resp.status().as_u16();
                        let ms = started.elapsed().as_millis() as u64;
                        (idx, Some(code), ms, code < 500)
                    }
                    Err(_) => {
                        let ms = started.elapsed().as_millis() as u64;
                        (idx, None, ms, false)
                    }
                }
            }
        })
        .buffer_unordered(8)
        .collect()
        .await;

    for (idx, status, latency_ms, ok) in results {
        if let Some(ing) = ingresses.get_mut(idx) {
            // Only populate probe fields if we got an HTTP response (avoid noisy DNS failures when running locally off-cluster)
            if status.is_some() {
                ing.probe_status = status;
                ing.probe_latency_ms = Some(latency_ms);
                ing.probe_ok = Some(ok);
            }
        }
    }
}
