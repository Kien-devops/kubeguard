use std::collections::HashMap;

use k8s_openapi::api::core::v1::Event;

use crate::crd::ErrorEvent;

pub type EventKey = (String, String, String); // (kind, namespace, name)

pub fn build_event_index(events: &[Event]) -> HashMap<EventKey, Vec<ErrorEvent>> {
    let mut index: HashMap<EventKey, Vec<ErrorEvent>> = HashMap::new();
    for ev in events {
        let kind = ev.involved_object.kind.clone().unwrap_or_default();
        let ns = ev.involved_object.namespace.clone().unwrap_or_default();
        let name = ev.involved_object.name.clone().unwrap_or_default();
        if kind.is_empty() || name.is_empty() {
            continue;
        }
        let item = ErrorEvent {
            event_type: ev.type_.clone(),
            reason: ev.reason.clone().unwrap_or_else(|| "Unknown".to_string()),
            message: ev.message.clone().unwrap_or_default(),
            count: ev.count,
            last_seen: ev
                .last_timestamp
                .as_ref()
                .map(|t| t.0.to_rfc3339())
                .or_else(|| ev.event_time.as_ref().map(|t| t.0.to_rfc3339())),
        };
        index.entry((kind, ns, name)).or_default().push(item);
    }

    for list in index.values_mut() {
        list.sort_by(|a, b| b.last_seen.cmp(&a.last_seen));
        list.truncate(10);
    }
    index
}

pub fn lookup_events(
    index: &HashMap<EventKey, Vec<ErrorEvent>>,
    kind: &str,
    ns: Option<&str>,
    name: &str,
) -> Vec<ErrorEvent> {
    index
        .get(&(
            kind.to_string(),
            ns.unwrap_or_default().to_string(),
            name.to_string(),
        ))
        .cloned()
        .unwrap_or_default()
}
