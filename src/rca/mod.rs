pub mod graph;
pub mod rules;
pub mod timeline;

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::{
    crd::{ErrorSeverity, IncidentPhase, ResourceRef},
    models::{
        compute_fingerprint, make_prefixed_cr_id, ErrorRecord, IncidentRecord, MonitorSnapshot,
    },
    rca::{
        graph::build_topology_graph, rules::evaluate_causal_rules,
        timeline::build_timeline_for_findings,
    },
};

fn build_pvc_owner_groups(
    snapshot: &MonitorSnapshot,
    replicaset_owners: &HashMap<(String, String), String>,
) -> HashMap<(String, String), String> {
    let mut map = HashMap::new();
    for pod in &snapshot.pods {
        if pod.phase != "Pending" || pod.issue.is_none() || pod.pvc_refs.is_empty() {
            continue;
        }
        if let (Some(okind), Some(oname)) = (&pod.owner_kind, &pod.owner_name) {
            let group_label = if okind == "ReplicaSet" {
                if let Some(dep) = replicaset_owners.get(&(pod.namespace.clone(), oname.clone())) {
                    format!("Deployment/{dep}")
                } else {
                    format!("{okind}/{oname}")
                }
            } else {
                format!("{okind}/{oname}")
            };
            for pvc in &pod.pvc_refs {
                map.entry((pod.namespace.clone(), pvc.clone()))
                    .or_insert_with(|| group_label.clone());
            }
        }
    }
    map
}

/// Determine a grouping key for related findings so they are correlated into a single Incident.
fn incident_group_key(
    err: &ErrorRecord,
    snapshot: &MonitorSnapshot,
    replicaset_owners: &HashMap<(String, String), String>,
    pvc_owner_groups: &HashMap<(String, String), String>,
) -> (Option<String>, String) {
    let ns = err.namespace.clone();
    let ns_str = ns.as_deref().unwrap_or("default");

    if err.resource_kind == "Pod" {
        if let Some(pod) = snapshot
            .pods
            .iter()
            .find(|p| p.namespace == ns_str && p.name == err.resource_name)
        {
            if let (Some(okind), Some(oname)) = (&pod.owner_kind, &pod.owner_name) {
                if okind == "ReplicaSet" {
                    if let Some(dep) = replicaset_owners.get(&(ns_str.to_string(), oname.clone())) {
                        return (ns, format!("Deployment/{dep}"));
                    }
                }
                return (ns, format!("{okind}/{oname}"));
            }
            if let Some(pvc) = pod.pvc_refs.first() {
                if err.symptom.contains("Pending") {
                    return (ns, format!("PVC/{pvc}"));
                }
            }
        }
    }

    if err.resource_kind == "PersistentVolumeClaim" {
        if let Some(owner_group) =
            pvc_owner_groups.get(&(ns_str.to_string(), err.resource_name.clone()))
        {
            return (ns, owner_group.clone());
        }
        return (ns, format!("PVC/{}", err.resource_name));
    }

    (ns, format!("{}/{}", err.resource_kind, err.resource_name))
}

/// Run deterministic RCA, build topology graph, group findings into Incidents, and populate timeline.
pub fn analyze_snapshot(
    snapshot: &mut MonitorSnapshot,
    replicaset_owners: &HashMap<(String, String), String>,
) {
    snapshot.topology = build_topology_graph(snapshot, replicaset_owners);
    let pvc_owner_groups = build_pvc_owner_groups(snapshot, replicaset_owners);

    let mut groups: BTreeMap<(Option<String>, String), Vec<&ErrorRecord>> = BTreeMap::new();
    for err in &snapshot.errors {
        let key = incident_group_key(err, snapshot, replicaset_owners, &pvc_owner_groups);
        groups.entry(key).or_default().push(err);
    }

    let mut incidents: Vec<IncidentRecord> = Vec::new();
    let mut all_timeline = Vec::new();

    for ((ns, group_label), findings) in groups {
        let eval = evaluate_causal_rules(&findings, snapshot);
        let timeline = build_timeline_for_findings(&findings);

        let max_sev = if findings
            .iter()
            .any(|f| f.severity == ErrorSeverity::Critical)
        {
            ErrorSeverity::Critical
        } else {
            ErrorSeverity::Warning
        };

        let top_confidence = eval.candidates.first().map(|c| c.confidence).unwrap_or(70);
        let title = eval
            .candidates
            .first()
            .map(|c| c.summary.clone())
            .unwrap_or_else(|| format!("Incident on {group_label}"));

        let finding_refs: Vec<String> = findings.iter().map(|f| f.id.clone()).collect();
        let mut related: Vec<ResourceRef> = Vec::new();
        let mut seen_rel: HashSet<(String, Option<String>, String)> = HashSet::new();
        for f in &findings {
            let r = ResourceRef {
                kind: f.resource_kind.clone(),
                namespace: f.namespace.clone(),
                name: f.resource_name.clone(),
                role: Some("affected".to_string()),
            };
            if seen_rel.insert((r.kind.clone(), r.namespace.clone(), r.name.clone())) {
                related.push(r);
            }
            for rr in &f.related_resources {
                if seen_rel.insert((rr.kind.clone(), rr.namespace.clone(), rr.name.clone())) {
                    related.push(rr.clone());
                }
            }
        }

        let timeline_start = timeline
            .first()
            .map(|t| t.timestamp.clone())
            .unwrap_or_else(|| findings[0].timestamp.clone());
        let timeline_end = timeline
            .last()
            .map(|t| t.timestamp.clone())
            .unwrap_or_else(|| findings[0].timestamp.clone());
        let evidence_count = timeline.len() as i32;

        all_timeline.extend(timeline.clone());

        let fp =
            compute_fingerprint(&["incident", ns.as_deref().unwrap_or("cluster"), &group_label]);
        let id = make_prefixed_cr_id("inc", "group", ns.as_deref(), &group_label, &fp[..6]);

        incidents.push(IncidentRecord {
            id,
            title,
            severity: max_sev,
            namespace: ns,
            phase: IncidentPhase::Open,
            root_cause_candidates: eval.candidates,
            confidence: top_confidence,
            finding_refs,
            related_resources: related,
            timeline_start,
            timeline_end,
            evidence_count,
            recommended_actions: eval.recommended_actions,
            suggested_checks: eval.suggested_checks,
            alternative_hypotheses: eval.alternative_hypotheses,
            timeline,
            fingerprint: fp,
            silenced: false,
            silenced_until: None,
        });
    }

    incidents.sort_by(|a, b| {
        a.severity
            .cmp(&b.severity)
            .then_with(|| b.confidence.cmp(&a.confidence))
            .then_with(|| a.id.cmp(&b.id))
    });

    all_timeline.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
    all_timeline.truncate(200);

    snapshot.status.active_incidents = Some(incidents.len() as i32);
    snapshot.incidents = incidents;
    snapshot.timeline = all_timeline;
    snapshot.health_score = crate::collectors::hygiene::compute_health_score(snapshot);
}
