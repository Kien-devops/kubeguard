use std::collections::{BTreeMap, HashMap, HashSet};

use k8s_openapi::api::{
    core::v1::{Endpoints, Service},
    networking::v1::Ingress,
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
    pub endpoints: &'a [Endpoints],
    pub endpoints_ok: bool,
    pub ingresses: &'a [Ingress],
    pub service_list_failed: bool,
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
        endpoints,
        endpoints_ok,
        ingresses,
        service_list_failed,
    } = inputs;
    let mut ready_ep_map: HashMap<(String, String), (usize, Vec<String>)> = HashMap::new();
    for ep in endpoints {
        let ns = ep.namespace().unwrap_or_else(|| "default".to_string());
        let name = ep.name_any();
        let mut count = 0usize;
        let mut target_pods = Vec::new();
        for subset in ep.subsets.as_deref().unwrap_or(&[]) {
            for addr in subset.addresses.as_deref().unwrap_or(&[]) {
                count += 1;
                if let Some(target) = addr.target_ref.as_ref() {
                    if target.kind.as_deref() == Some("Pod") {
                        if let Some(pod_name) = target.name.as_ref() {
                            if !target_pods.contains(pod_name) {
                                target_pods.push(pod_name.clone());
                            }
                        }
                    }
                }
            }
        }
        ready_ep_map.insert((ns, name), (count, target_pods));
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
            .cloned()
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

        if let Some(rules) = ing.spec.as_ref().and_then(|s| s.rules.as_ref()) {
            for rule in rules {
                if let Some(h) = &rule.host {
                    hosts.push(h.clone());
                }
                if let Some(http) = &rule.http {
                    for path in &http.paths {
                        if let Some(svc_backend) = &path.backend.service {
                            let target_svc = &svc_backend.name;
                            if !backend_services.contains(target_svc) {
                                backend_services.push(target_svc.clone());
                            }
                            let port_exists =
                                match service_ports.get(&(ns.clone(), target_svc.clone())) {
                                    None => {
                                        if !service_list_failed {
                                            missing_backends
                                                .push(format!("Service '{target_svc}' not found"));
                                        }
                                        continue;
                                    }
                                    Some(ports) => {
                                        if let Some(p) = &svc_backend.port {
                                            if let Some(num) = p.number {
                                                ports.contains(&num)
                                            } else if let Some(pname) = &p.name {
                                                service_names_by_ns
                                                    .get(&ns)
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
                                missing_backends
                                    .push(format!("Service '{target_svc}' missing target port"));
                            }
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
        });
    }

    (service_summaries, services_health, ingress_summaries)
}
