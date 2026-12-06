use std::collections::{HashMap, HashSet};

use crate::models::{MonitorSnapshot, TopologyEdge, TopologyGraph, TopologyNode};

fn node_id(kind: &str, ns: Option<&str>, name: &str) -> String {
    match ns {
        Some(n) if !n.is_empty() => format!("{kind}:{n}/{name}"),
        _ => format!("{kind}:{name}"),
    }
}

fn ensure_node(
    nodes: &mut Vec<TopologyNode>,
    node_indices: &mut HashMap<String, usize>,
    node: TopologyNode,
) -> usize {
    if let Some(&idx) = node_indices.get(&node.id) {
        idx
    } else {
        let idx = nodes.len();
        node_indices.insert(node.id.clone(), idx);
        nodes.push(node);
        idx
    }
}

/// Build a deterministic cluster dependency topology graph from a `MonitorSnapshot`.
/// Only references ConfigMap/Secret metadata names — never reads secret values.
pub fn build_topology_graph(
    snapshot: &MonitorSnapshot,
    replicaset_owners: &HashMap<(String, String), String>,
) -> TopologyGraph {
    let mut nodes: Vec<TopologyNode> = Vec::new();
    let mut edges: Vec<TopologyEdge> = Vec::new();
    let mut node_indices: HashMap<String, usize> = HashMap::new();
    let mut seen_edges: HashSet<(String, String, String)> = HashSet::new();

    let mut add_edge = |from: String, to: String, relation: &str| {
        let key = (from.clone(), to.clone(), relation.to_string());
        if seen_edges.insert(key) {
            edges.push(TopologyEdge {
                from,
                to,
                relation: relation.to_string(),
            });
        }
    };

    for n in &snapshot.nodes {
        ensure_node(
            &mut nodes,
            &mut node_indices,
            TopologyNode {
                id: node_id("Node", None, &n.name),
                kind: "Node".to_string(),
                namespace: None,
                name: n.name.clone(),
                healthy: n.ready && n.conditions.is_empty(),
                status_label: Some(if n.ready { "Ready" } else { "NotReady" }.to_string()),
            },
        );
    }

    for w in &snapshot.workloads {
        ensure_node(
            &mut nodes,
            &mut node_indices,
            TopologyNode {
                id: node_id(&w.kind, Some(&w.namespace), &w.name),
                kind: w.kind.clone(),
                namespace: Some(w.namespace.clone()),
                name: w.name.clone(),
                healthy: w.healthy,
                status_label: Some(format!("{}/{}", w.ready, w.desired)),
            },
        );
    }

    for pvc in &snapshot.pvcs {
        ensure_node(
            &mut nodes,
            &mut node_indices,
            TopologyNode {
                id: node_id("PersistentVolumeClaim", Some(&pvc.namespace), &pvc.name),
                kind: "PersistentVolumeClaim".to_string(),
                namespace: Some(pvc.namespace.clone()),
                name: pvc.name.clone(),
                healthy: pvc.healthy,
                status_label: Some(pvc.phase.clone()),
            },
        );
    }

    for pod in &snapshot.pods {
        let pid = node_id("Pod", Some(&pod.namespace), &pod.name);
        let all_ready = pod
            .ready
            .split_once('/')
            .map(|(r, t)| r == t)
            .unwrap_or(true);
        let pod_healthy = pod.issue.is_none()
            && (pod.phase == "Succeeded" || (pod.phase == "Running" && all_ready));
        ensure_node(
            &mut nodes,
            &mut node_indices,
            TopologyNode {
                id: pid.clone(),
                kind: "Pod".to_string(),
                namespace: Some(pod.namespace.clone()),
                name: pod.name.clone(),
                healthy: pod_healthy,
                status_label: Some(pod.phase.clone()),
            },
        );

        if let (Some(okind), Some(oname)) = (&pod.owner_kind, &pod.owner_name) {
            if okind == "ReplicaSet" {
                let rsid = node_id("ReplicaSet", Some(&pod.namespace), oname);
                let rs_idx = ensure_node(
                    &mut nodes,
                    &mut node_indices,
                    TopologyNode {
                        id: rsid.clone(),
                        kind: "ReplicaSet".to_string(),
                        namespace: Some(pod.namespace.clone()),
                        name: oname.clone(),
                        healthy: pod_healthy,
                        status_label: None,
                    },
                );
                nodes[rs_idx].healthy &= pod_healthy;
                add_edge(rsid.clone(), pid.clone(), "owns");

                if let Some(dep_name) =
                    replicaset_owners.get(&(pod.namespace.clone(), oname.clone()))
                {
                    let dep_id = node_id("Deployment", Some(&pod.namespace), dep_name);
                    ensure_node(
                        &mut nodes,
                        &mut node_indices,
                        TopologyNode {
                            id: dep_id.clone(),
                            kind: "Deployment".to_string(),
                            namespace: Some(pod.namespace.clone()),
                            name: dep_name.clone(),
                            healthy: true,
                            status_label: Some("External".to_string()),
                        },
                    );
                    add_edge(dep_id, rsid, "manages");
                }
            } else {
                let owner_id = node_id(okind, Some(&pod.namespace), oname);
                ensure_node(
                    &mut nodes,
                    &mut node_indices,
                    TopologyNode {
                        id: owner_id.clone(),
                        kind: okind.clone(),
                        namespace: Some(pod.namespace.clone()),
                        name: oname.clone(),
                        healthy: true,
                        status_label: Some("Owner".to_string()),
                    },
                );
                add_edge(owner_id, pid.clone(), "owns");
            }
        }

        if let Some(nname) = &pod.node_name {
            let nid = node_id("Node", None, nname);
            ensure_node(
                &mut nodes,
                &mut node_indices,
                TopologyNode {
                    id: nid.clone(),
                    kind: "Node".to_string(),
                    namespace: None,
                    name: nname.clone(),
                    healthy: false,
                    status_label: Some("Missing".to_string()),
                },
            );
            add_edge(pid.clone(), nid, "scheduled-on");
        }

        for pvc in &pod.pvc_refs {
            let pvc_id = node_id("PersistentVolumeClaim", Some(&pod.namespace), pvc);
            ensure_node(
                &mut nodes,
                &mut node_indices,
                TopologyNode {
                    id: pvc_id.clone(),
                    kind: "PersistentVolumeClaim".to_string(),
                    namespace: Some(pod.namespace.clone()),
                    name: pvc.clone(),
                    healthy: false,
                    status_label: Some("Missing".to_string()),
                },
            );
            add_edge(pid.clone(), pvc_id, "mounts");
        }

        for cm in &pod.config_map_refs {
            let cm_id = node_id("ConfigMap", Some(&pod.namespace), cm);
            ensure_node(
                &mut nodes,
                &mut node_indices,
                TopologyNode {
                    id: cm_id.clone(),
                    kind: "ConfigMap".to_string(),
                    namespace: Some(pod.namespace.clone()),
                    name: cm.clone(),
                    healthy: true,
                    status_label: Some("metadata".to_string()),
                },
            );
            add_edge(pid.clone(), cm_id, "references");
        }

        for sec in &pod.secret_refs {
            let sec_id = node_id("Secret", Some(&pod.namespace), sec);
            ensure_node(
                &mut nodes,
                &mut node_indices,
                TopologyNode {
                    id: sec_id.clone(),
                    kind: "Secret".to_string(),
                    namespace: Some(pod.namespace.clone()),
                    name: sec.clone(),
                    healthy: true,
                    status_label: Some("metadata-only".to_string()),
                },
            );
            add_edge(pid.clone(), sec_id, "references");
        }
    }

    for svc in &snapshot.services {
        let sid = node_id("Service", Some(&svc.namespace), &svc.name);
        ensure_node(
            &mut nodes,
            &mut node_indices,
            TopologyNode {
                id: sid.clone(),
                kind: "Service".to_string(),
                namespace: Some(svc.namespace.clone()),
                name: svc.name.clone(),
                healthy: svc.healthy,
                status_label: Some(format!("{} ep", svc.ready_endpoints)),
            },
        );
        for pod_name in &svc.target_pods {
            let pid = node_id("Pod", Some(&svc.namespace), pod_name);
            ensure_node(
                &mut nodes,
                &mut node_indices,
                TopologyNode {
                    id: pid.clone(),
                    kind: "Pod".to_string(),
                    namespace: Some(svc.namespace.clone()),
                    name: pod_name.clone(),
                    healthy: false,
                    status_label: Some("Unknown".to_string()),
                },
            );
            add_edge(sid.clone(), pid, "routes-to");
        }
    }

    for ing in &snapshot.ingresses {
        let iid = node_id("Ingress", Some(&ing.namespace), &ing.name);
        ensure_node(
            &mut nodes,
            &mut node_indices,
            TopologyNode {
                id: iid.clone(),
                kind: "Ingress".to_string(),
                namespace: Some(ing.namespace.clone()),
                name: ing.name.clone(),
                healthy: ing.healthy,
                status_label: Some(if ing.healthy { "OK" } else { "Broken" }.to_string()),
            },
        );
        for svc_name in &ing.backend_services {
            let sid = node_id("Service", Some(&ing.namespace), svc_name);
            ensure_node(
                &mut nodes,
                &mut node_indices,
                TopologyNode {
                    id: sid.clone(),
                    kind: "Service".to_string(),
                    namespace: Some(ing.namespace.clone()),
                    name: svc_name.clone(),
                    healthy: false,
                    status_label: Some("Missing".to_string()),
                },
            );
            add_edge(iid.clone(), sid, "routes-to");
        }
    }

    TopologyGraph { nodes, edges }
}
