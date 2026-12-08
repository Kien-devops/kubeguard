use std::{collections::HashMap, time::Duration};

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::json;
use tracing::{info, warn};

use crate::{
    crd::ErrorSeverity,
    models::{ErrorRecord, IncidentRecord},
};

const DEFAULT_COOLDOWN_SECS: u64 = 900;
const MAX_TRACKED_NOTIFICATIONS: usize = 1000;

/// Sanitized notification channel status exposed via `/api/policies` (booleans only, no secrets).
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationChannelSummary {
    pub telegram: bool,
    pub discord: bool,
    pub slack: bool,
    pub webhook: bool,
    pub cooldown_seconds: u64,
}

#[derive(Clone, Debug)]
pub struct NotificationConfig {
    pub telegram_bot_token: Option<String>,
    pub telegram_chat_id: Option<String>,
    pub discord_webhook_url: Option<String>,
    pub slack_webhook_url: Option<String>,
    pub webhook_url: Option<String>,
    pub cooldown_seconds: u64,
}

impl NotificationConfig {
    pub fn from_env() -> Self {
        let env_opt = |key: &str| {
            std::env::var(key)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let cooldown_seconds = std::env::var("KUBEGUARD_NOTIFY_COOLDOWN_SECS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(|v| v.clamp(30, 86_400))
            .unwrap_or(DEFAULT_COOLDOWN_SECS);

        Self {
            telegram_bot_token: env_opt("KUBEGUARD_TELEGRAM_BOT_TOKEN"),
            telegram_chat_id: env_opt("KUBEGUARD_TELEGRAM_CHAT_ID"),
            discord_webhook_url: env_opt("KUBEGUARD_DISCORD_WEBHOOK_URL"),
            slack_webhook_url: env_opt("KUBEGUARD_SLACK_WEBHOOK_URL"),
            webhook_url: env_opt("KUBEGUARD_WEBHOOK_URL"),
            cooldown_seconds,
        }
    }

    pub fn any_enabled(&self) -> bool {
        (self.telegram_bot_token.is_some() && self.telegram_chat_id.is_some())
            || self.discord_webhook_url.is_some()
            || self.slack_webhook_url.is_some()
            || self.webhook_url.is_some()
    }

    pub fn summary(&self) -> NotificationChannelSummary {
        NotificationChannelSummary {
            telegram: self.telegram_bot_token.is_some() && self.telegram_chat_id.is_some(),
            discord: self.discord_webhook_url.is_some(),
            slack: self.slack_webhook_url.is_some(),
            webhook: self.webhook_url.is_some(),
            cooldown_seconds: self.cooldown_seconds,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertKind {
    New,
    Escalated,
    Reminder,
    Resolved,
}

#[derive(Clone, Debug)]
pub struct AlertMessage {
    pub kind: AlertKind,
    pub fingerprint: String,
    pub title: String,
    pub namespace: Option<String>,
    pub severity: ErrorSeverity,
    pub confidence: i32,
    pub top_root_cause: Option<String>,
    pub finding_refs: Vec<String>,
    pub suggested_command: Option<String>,
}

#[derive(Clone, Debug)]
struct NotifiedState {
    severity: ErrorSeverity,
    last_sent: DateTime<Utc>,
    title: String,
    namespace: Option<String>,
    confidence: i32,
}

/// Stateful incident notification deduplicator with cooldown and recovery notifications.
pub struct NotificationDispatcher {
    config: NotificationConfig,
    client: reqwest::Client,
    active: HashMap<String, NotifiedState>,
}

impl NotificationDispatcher {
    pub fn new(config: NotificationConfig) -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            config,
            client,
            active: HashMap::new(),
        }
    }

    pub fn from_env() -> Self {
        Self::new(NotificationConfig::from_env())
    }

    pub fn is_enabled(&self) -> bool {
        self.config.any_enabled()
    }

    /// Compute which alerts should be emitted for the current snapshot's incidents.
    pub fn evaluate_diff(
        &mut self,
        incidents: &[IncidentRecord],
        now: DateTime<Utc>,
    ) -> Vec<AlertMessage> {
        let mut alerts = Vec::new();
        let mut current_fps = HashMap::new();

        for inc in incidents {
            current_fps.insert(inc.fingerprint.clone(), inc);
            let top_rc = inc.root_cause_candidates.first().map(|c| c.summary.clone());
            let cmd = inc.suggested_checks.first().cloned();

            match self.active.get_mut(&inc.fingerprint) {
                None => {
                    self.active.insert(
                        inc.fingerprint.clone(),
                        NotifiedState {
                            severity: inc.severity,
                            last_sent: now,
                            title: inc.title.clone(),
                            namespace: inc.namespace.clone(),
                            confidence: inc.confidence,
                        },
                    );
                    alerts.push(AlertMessage {
                        kind: AlertKind::New,
                        fingerprint: inc.fingerprint.clone(),
                        title: inc.title.clone(),
                        namespace: inc.namespace.clone(),
                        severity: inc.severity,
                        confidence: inc.confidence,
                        top_root_cause: top_rc,
                        finding_refs: inc.finding_refs.clone(),
                        suggested_command: cmd,
                    });
                }
                Some(prev) => {
                    let escalated = prev.severity == ErrorSeverity::Warning
                        && inc.severity == ErrorSeverity::Critical;
                    let cooldown_elapsed =
                        (now - prev.last_sent).num_seconds() >= self.config.cooldown_seconds as i64;

                    if escalated || cooldown_elapsed {
                        prev.severity = inc.severity;
                        prev.last_sent = now;
                        prev.title = inc.title.clone();
                        prev.namespace = inc.namespace.clone();
                        prev.confidence = inc.confidence;
                        alerts.push(AlertMessage {
                            kind: if escalated {
                                AlertKind::Escalated
                            } else {
                                AlertKind::Reminder
                            },
                            fingerprint: inc.fingerprint.clone(),
                            title: inc.title.clone(),
                            namespace: inc.namespace.clone(),
                            severity: inc.severity,
                            confidence: inc.confidence,
                            top_root_cause: top_rc,
                            finding_refs: inc.finding_refs.clone(),
                            suggested_command: cmd,
                        });
                    }
                }
            }
        }

        let resolved_fps: Vec<String> = self
            .active
            .keys()
            .filter(|fp| !current_fps.contains_key(*fp))
            .cloned()
            .collect();

        for fp in resolved_fps {
            if let Some(prev) = self.active.remove(&fp) {
                alerts.push(AlertMessage {
                    kind: AlertKind::Resolved,
                    fingerprint: fp,
                    title: prev.title,
                    namespace: prev.namespace,
                    severity: prev.severity,
                    confidence: prev.confidence,
                    top_root_cause: None,
                    finding_refs: Vec::new(),
                    suggested_command: None,
                });
            }
        }

        if self.active.len() > MAX_TRACKED_NOTIFICATIONS {
            let excess = self.active.len() - MAX_TRACKED_NOTIFICATIONS;
            let mut entries: Vec<(String, DateTime<Utc>)> = self
                .active
                .iter()
                .map(|(k, v)| (k.clone(), v.last_sent))
                .collect();
            entries.sort_by_key(|(_, ts)| *ts);
            for (k, _) in entries.into_iter().take(excess) {
                self.active.remove(&k);
            }
        }

        alerts
    }

    /// Format an enriched alert message with RCA summary, up to 5 log lines, and a kubectl command.
    pub fn format_alert_markdown(msg: &AlertMessage, errors: &[ErrorRecord]) -> String {
        let prefix = match msg.kind {
            AlertKind::New => "[NEW INCIDENT]",
            AlertKind::Escalated => "[ESCALATED]",
            AlertKind::Reminder => "[ACTIVE REMINDER]",
            AlertKind::Resolved => "[RESOLVED]",
        };
        let ns = msg.namespace.as_deref().unwrap_or("cluster");
        let mut lines = vec![format!(
            "{prefix} {} ({:?}, ns: {}, confidence: {}%)",
            msg.title, msg.severity, ns, msg.confidence
        )];

        if let Some(rc) = &msg.top_root_cause {
            lines.push(format!("Root Cause: {rc}"));
        }

        if msg.kind != AlertKind::Resolved {
            let snippet_lines: Vec<&str> = errors
                .iter()
                .filter(|e| msg.finding_refs.contains(&e.id))
                .filter_map(|e| e.log_snippet.as_deref())
                .flat_map(|s| s.lines())
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .take(5)
                .collect();
            if !snippet_lines.is_empty() {
                lines.push("Log Excerpt:".to_string());
                for l in snippet_lines {
                    lines.push(format!("  {l}"));
                }
            }

            if let Some(cmd) = &msg.suggested_command {
                lines.push(format!("Check: `{cmd}`"));
            }
        }

        lines.join("\n")
    }

    /// Evaluate incident diffs and dispatch enriched alerts concurrently to configured channels.
    pub async fn notify_incidents(&mut self, incidents: &[IncidentRecord], errors: &[ErrorRecord]) {
        if !self.is_enabled() {
            return;
        }
        let unsilenced: Vec<IncidentRecord> = incidents
            .iter()
            .filter(|i| !i.silenced)
            .cloned()
            .collect();
        let alerts = self.evaluate_diff(&unsilenced, Utc::now());
        if alerts.is_empty() {
            return;
        }

        for alert in alerts {
            let text = Self::format_alert_markdown(&alert, errors);
            info!(
                audit = "notification_dispatched",
                kind = ?alert.kind,
                fingerprint = %alert.fingerprint,
                title = %alert.title,
                "Dispatching incident notification"
            );

            let mut tasks = Vec::new();
            if let (Some(token), Some(chat_id)) = (
                self.config.telegram_bot_token.clone(),
                self.config.telegram_chat_id.clone(),
            ) {
                let client = self.client.clone();
                let msg = text.clone();
                tasks.push(tokio::spawn(async move {
                    let url = format!("https://api.telegram.org/bot{token}/sendMessage");
                    if let Err(err) = client
                        .post(url)
                        .json(&json!({ "chat_id": chat_id, "text": msg }))
                        .send()
                        .await
                    {
                        warn!(channel = "telegram", error = %err, "Failed to send notification");
                    }
                }));
            }

            if let Some(url) = self.config.discord_webhook_url.clone() {
                let client = self.client.clone();
                let msg = text.clone();
                tasks.push(tokio::spawn(async move {
                    if let Err(err) = client
                        .post(url)
                        .json(&json!({ "content": msg }))
                        .send()
                        .await
                    {
                        warn!(channel = "discord", error = %err, "Failed to send notification");
                    }
                }));
            }

            if let Some(url) = self.config.slack_webhook_url.clone() {
                let client = self.client.clone();
                let msg = text.clone();
                tasks.push(tokio::spawn(async move {
                    if let Err(err) = client.post(url).json(&json!({ "text": msg })).send().await {
                        warn!(channel = "slack", error = %err, "Failed to send notification");
                    }
                }));
            }

            if let Some(url) = self.config.webhook_url.clone() {
                let client = self.client.clone();
                let payload = json!({
                    "kind": format!("{:?}", alert.kind),
                    "fingerprint": alert.fingerprint,
                    "title": alert.title,
                    "namespace": alert.namespace,
                    "severity": format!("{:?}", alert.severity),
                    "confidence": alert.confidence,
                    "rootCause": alert.top_root_cause,
                    "suggestedCommand": alert.suggested_command,
                    "message": text,
                });
                tasks.push(tokio::spawn(async move {
                    if let Err(err) = client.post(url).json(&payload).send().await {
                        warn!(channel = "webhook", error = %err, "Failed to send notification");
                    }
                }));
            }

            for t in tasks {
                let _ = t.await;
            }
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelTestResult {
    pub channel: String,
    pub ok: bool,
    pub detail: String,
}

/// Send a one-off test notification to every configured channel and report per-channel results.
pub async fn send_test_notification(config: &NotificationConfig) -> Vec<ChannelTestResult> {
    let mut results = Vec::new();
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
    {
        Ok(c) => c,
        Err(err) => {
            results.push(ChannelTestResult {
                channel: "http_client".to_string(),
                ok: false,
                detail: err.to_string(),
            });
            return results;
        }
    };

    let ts = Utc::now().to_rfc3339();
    let text = format!(
        "[KubeGuard TEST] Notification channel check succeeded at {ts}."
    );

    if let (Some(token), Some(chat_id)) = (
        config.telegram_bot_token.as_deref(),
        config.telegram_chat_id.as_deref(),
    ) {
        let url = format!("https://api.telegram.org/bot{token}/sendMessage");
        let res = client
            .post(url)
            .json(&json!({ "chat_id": chat_id, "text": text }))
            .send()
            .await;
        results.push(match res {
            Ok(r) if r.status().is_success() => ChannelTestResult {
                channel: "telegram".to_string(),
                ok: true,
                detail: format!("HTTP {}", r.status().as_u16()),
            },
            Ok(r) => ChannelTestResult {
                channel: "telegram".to_string(),
                ok: false,
                detail: format!("HTTP {}", r.status().as_u16()),
            },
            Err(e) => ChannelTestResult {
                channel: "telegram".to_string(),
                ok: false,
                detail: e.to_string(),
            },
        });
    }

    if let Some(url) = config.discord_webhook_url.as_deref() {
        let res = client.post(url).json(&json!({ "content": text })).send().await;
        results.push(match res {
            Ok(r) if r.status().is_success() => ChannelTestResult {
                channel: "discord".to_string(),
                ok: true,
                detail: format!("HTTP {}", r.status().as_u16()),
            },
            Ok(r) => ChannelTestResult {
                channel: "discord".to_string(),
                ok: false,
                detail: format!("HTTP {}", r.status().as_u16()),
            },
            Err(e) => ChannelTestResult {
                channel: "discord".to_string(),
                ok: false,
                detail: e.to_string(),
            },
        });
    }

    if let Some(url) = config.slack_webhook_url.as_deref() {
        let res = client.post(url).json(&json!({ "text": text })).send().await;
        results.push(match res {
            Ok(r) if r.status().is_success() => ChannelTestResult {
                channel: "slack".to_string(),
                ok: true,
                detail: format!("HTTP {}", r.status().as_u16()),
            },
            Ok(r) => ChannelTestResult {
                channel: "slack".to_string(),
                ok: false,
                detail: format!("HTTP {}", r.status().as_u16()),
            },
            Err(e) => ChannelTestResult {
                channel: "slack".to_string(),
                ok: false,
                detail: e.to_string(),
            },
        });
    }

    if let Some(url) = config.webhook_url.as_deref() {
        let res = client
            .post(url)
            .json(&json!({ "kind": "Test", "message": text, "timestamp": ts }))
            .send()
            .await;
        results.push(match res {
            Ok(r) if r.status().is_success() => ChannelTestResult {
                channel: "webhook".to_string(),
                ok: true,
                detail: format!("HTTP {}", r.status().as_u16()),
            },
            Ok(r) => ChannelTestResult {
                channel: "webhook".to_string(),
                ok: false,
                detail: format!("HTTP {}", r.status().as_u16()),
            },
            Err(e) => ChannelTestResult {
                channel: "webhook".to_string(),
                ok: false,
                detail: e.to_string(),
            },
        });
    }

    results
}
