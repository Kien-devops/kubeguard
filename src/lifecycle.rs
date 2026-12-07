use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};

use crate::{
    crd::{ErrorSeverity, FindingStatus, SystemError},
    models::{compute_fingerprint, ErrorRecord},
};

const RESOLVED_TTL_SECS: i64 = 3600;
const MAX_TRACKED_ENTRIES: usize = 5000;

#[derive(Clone, Debug)]
struct TrackedEntry {
    first_seen: String,
    last_seen: String,
    last_seen_ts: DateTime<Utc>,
    occurrences: i64,
    active: bool,
    resolved_at: Option<String>,
    resolved_at_ts: Option<DateTime<Utc>>,
}

/// Tracks finding lifecycle (`firstSeen`, `lastSeen`, `occurrences`, `resolvedAt`, `status`)
/// and deduplicates findings by stable `fingerprint` with bounded memory retention.
#[derive(Clone, Default)]
pub struct FindingTracker {
    entries: HashMap<String, TrackedEntry>,
}

impl FindingTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn tracked_len(&self) -> usize {
        self.entries.len()
    }

    /// Hydrate lifecycle history (`firstSeen`, `lastSeen`, `occurrences`, `resolvedAt`)
    /// from existing `SystemError` CRs on startup so pod restarts do not reset counters.
    pub fn hydrate_from_crds(&mut self, items: &[SystemError]) {
        for cr in items {
            let Some(fp) = cr.spec.fingerprint.as_ref().filter(|s| !s.is_empty()) else {
                continue;
            };
            let last_seen = cr
                .spec
                .last_seen
                .clone()
                .unwrap_or_else(|| cr.spec.timestamp.clone());
            let first_seen = cr
                .spec
                .first_seen
                .clone()
                .unwrap_or_else(|| last_seen.clone());
            let last_seen_ts = DateTime::parse_from_rfc3339(&last_seen)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            let resolved_at_ts = cr
                .spec
                .resolved_at
                .as_deref()
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|d| d.with_timezone(&Utc));
            let active = cr.spec.status.unwrap_or(FindingStatus::Active) == FindingStatus::Active;

            self.entries.entry(fp.clone()).or_insert(TrackedEntry {
                first_seen,
                last_seen,
                last_seen_ts,
                occurrences: cr.spec.occurrences.unwrap_or(1).max(1),
                active,
                resolved_at: cr.spec.resolved_at.clone(),
                resolved_at_ts,
            });
        }
    }

    /// Deduplicate findings by fingerprint and enrich each finding with lifecycle metadata.
    pub fn apply(&mut self, raw_errors: Vec<ErrorRecord>, now: &str) -> Vec<ErrorRecord> {
        let now_dt = DateTime::parse_from_rfc3339(now)
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now());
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

        let active_fps: HashSet<String> = deduped.keys().cloned().collect();

        // Mark previously active entries that disappeared as resolved
        for (fp, entry) in self.entries.iter_mut() {
            if entry.active && !active_fps.contains(fp) {
                entry.active = false;
                entry.resolved_at = Some(now.to_string());
                entry.resolved_at_ts = Some(now_dt);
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
                        e.resolved_at_ts = None;
                    }
                    e.last_seen = now.to_string();
                    e.last_seen_ts = now_dt;
                    e.occurrences += 1;
                })
                .or_insert_with(|| TrackedEntry {
                    first_seen: now.to_string(),
                    last_seen: now.to_string(),
                    last_seen_ts: now_dt,
                    occurrences: 1,
                    active: true,
                    resolved_at: None,
                    resolved_at_ts: None,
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

        // Prune resolved entries past TTL
        self.entries.retain(|_, entry| {
            entry.active
                || entry
                    .resolved_at_ts
                    .map(|ts| (now_dt - ts).num_seconds() < RESOLVED_TTL_SECS)
                    .unwrap_or(false)
        });

        // Enforce hard entry cap by evicting oldest resolved entries first
        if self.entries.len() > MAX_TRACKED_ENTRIES {
            let mut inactive: Vec<(String, DateTime<Utc>)> = self
                .entries
                .iter()
                .filter(|(_, e)| !e.active)
                .map(|(k, e)| (k.clone(), e.resolved_at_ts.unwrap_or(e.last_seen_ts)))
                .collect();
            inactive.sort_by_key(|(_, ts)| *ts);
            let mut excess = self.entries.len() - MAX_TRACKED_ENTRIES;
            for (k, _) in inactive {
                if excess == 0 {
                    break;
                }
                if self.entries.remove(&k).is_some() {
                    excess -= 1;
                }
            }
            if excess > 0 {
                let mut remaining: Vec<(String, DateTime<Utc>)> = self
                    .entries
                    .iter()
                    .filter(|(k, _)| !active_fps.contains(*k))
                    .map(|(k, e)| (k.clone(), e.last_seen_ts))
                    .collect();
                remaining.sort_by_key(|(_, ts)| *ts);
                for (k, _) in remaining {
                    if excess == 0 {
                        break;
                    }
                    if self.entries.remove(&k).is_some() {
                        excess -= 1;
                    }
                }
            }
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
