use std::collections::HashMap;

use crate::{
    crd::{ErrorSeverity, FindingStatus},
    models::{compute_fingerprint, ErrorRecord},
};

#[derive(Clone, Debug)]
struct TrackedEntry {
    first_seen: String,
    last_seen: String,
    occurrences: i64,
    active: bool,
    resolved_at: Option<String>,
}

/// Tracks finding lifecycle (`firstSeen`, `lastSeen`, `occurrences`, `resolvedAt`, `status`)
/// and deduplicates findings by stable `fingerprint`.
#[derive(Clone, Default)]
pub struct FindingTracker {
    entries: HashMap<String, TrackedEntry>,
}

impl FindingTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Deduplicate findings by fingerprint and enrich each finding with lifecycle metadata.
    pub fn apply(&mut self, raw_errors: Vec<ErrorRecord>, now: &str) -> Vec<ErrorRecord> {
        let mut deduped: HashMap<String, ErrorRecord> = HashMap::new();

        for mut err in raw_errors {
            let fp = err.fingerprint.clone().unwrap_or_else(|| {
                compute_fingerprint(&[
                    &err.resource_kind,
                    err.namespace.as_deref().unwrap_or("cluster"),
                    &err.resource_name,
                    &err.id,
                ])
            });
            err.fingerprint = Some(fp.clone());

            match deduped.get_mut(&fp) {
                Some(existing) => {
                    if err.severity == ErrorSeverity::Critical {
                        existing.severity = ErrorSeverity::Critical;
                    }
                    if !err.symptom.is_empty() && !existing.symptom.contains(&err.symptom) {
                        existing.symptom = format!("{}; {}", existing.symptom, err.symptom);
                    }
                    if existing.log_snippet.is_none() {
                        existing.log_snippet = err.log_snippet;
                    }
                    for ev in err.events {
                        if !existing
                            .events
                            .iter()
                            .any(|e| e.reason == ev.reason && e.message == ev.message)
                        {
                            existing.events.push(ev);
                        }
                    }
                    for cmd in err.suggested_commands {
                        if !existing.suggested_commands.contains(&cmd) {
                            existing.suggested_commands.push(cmd);
                        }
                    }
                    for ev_ref in err.evidence_refs {
                        existing.evidence_refs.push(ev_ref);
                    }
                    for rel in err.related_resources {
                        if !existing.related_resources.contains(&rel) {
                            existing.related_resources.push(rel);
                        }
                    }
                }
                None => {
                    deduped.insert(fp, err);
                }
            }
        }

        let active_fps: std::collections::HashSet<String> = deduped.keys().cloned().collect();

        // Mark previously active entries that disappeared as resolved
        for (fp, entry) in self.entries.iter_mut() {
            if entry.active && !active_fps.contains(fp) {
                entry.active = false;
                entry.resolved_at = Some(now.to_string());
            }
        }

        let mut result: Vec<ErrorRecord> = Vec::with_capacity(deduped.len());
        for (fp, mut err) in deduped {
            let entry = self
                .entries
                .entry(fp)
                .and_modify(|e| {
                    if !e.active {
                        // Re-opened finding
                        e.active = true;
                        e.resolved_at = None;
                    }
                    e.last_seen = now.to_string();
                    e.occurrences += 1;
                })
                .or_insert_with(|| TrackedEntry {
                    first_seen: now.to_string(),
                    last_seen: now.to_string(),
                    occurrences: 1,
                    active: true,
                    resolved_at: None,
                });

            err.first_seen = Some(entry.first_seen.clone());
            err.last_seen = Some(entry.last_seen.clone());
            err.occurrences = Some(entry.occurrences);
            err.resolved_at = entry.resolved_at.clone();
            err.status = Some(if entry.active {
                FindingStatus::Active
            } else {
                FindingStatus::Resolved
            });
            result.push(err);
        }

        result.sort_by(|a, b| {
            a.severity
                .cmp(&b.severity)
                .then_with(|| a.namespace.cmp(&b.namespace))
                .then_with(|| a.resource_name.cmp(&b.resource_name))
        });

        result
    }
}
