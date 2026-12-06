use crate::models::{ErrorRecord, TimelineEvent};

/// Build a chronological timeline of events, findings, and log matches for a slice of findings.
pub fn build_timeline_for_findings(findings: &[&ErrorRecord]) -> Vec<TimelineEvent> {
    let mut events: Vec<TimelineEvent> = Vec::new();

    for f in findings {
        events.push(TimelineEvent {
            timestamp: f.first_seen.clone().unwrap_or_else(|| f.timestamp.clone()),
            kind: f.resource_kind.clone(),
            source: "KubeGuard".to_string(),
            resource: f.resource_name.clone(),
            namespace: f.namespace.clone(),
            title: format!("{}/{} fault detected", f.resource_kind, f.resource_name),
            detail: f.symptom.clone(),
            severity: f.severity,
        });

        for ev in &f.events {
            events.push(TimelineEvent {
                timestamp: ev.last_seen.clone().unwrap_or_else(|| f.timestamp.clone()),
                kind: "Event".to_string(),
                source: ev
                    .event_type
                    .clone()
                    .unwrap_or_else(|| "Normal".to_string()),
                resource: f.resource_name.clone(),
                namespace: f.namespace.clone(),
                title: ev.reason.clone(),
                detail: ev.message.clone(),
                severity: f.severity,
            });
        }

        if let Some(snippet) = &f.log_snippet {
            let first_line = snippet
                .lines()
                .find(|l| !l.trim().is_empty() && !l.starts_with('['))
                .unwrap_or("Log pattern matched");
            events.push(TimelineEvent {
                timestamp: f.last_seen.clone().unwrap_or_else(|| f.timestamp.clone()),
                kind: "Logs".to_string(),
                source: "ContainerLogs".to_string(),
                resource: f.resource_name.clone(),
                namespace: f.namespace.clone(),
                title: "Matching error log".to_string(),
                detail: first_line.to_string(),
                severity: f.severity,
            });
        }
    }

    events.sort_by(|a, b| a.timestamp.cmp(&b.timestamp));
    events
}
