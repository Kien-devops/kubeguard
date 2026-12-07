use std::time::Duration;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::models::{ErrorRecord, IncidentRecord};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AiProvider {
    Gemini,
    OpenAi,
    Ollama,
}

#[derive(Clone, Debug)]
pub struct AiConfig {
    pub provider: AiProvider,
    pub api_key: Option<String>,
    pub model: String,
    pub base_url: Option<String>,
}

impl AiConfig {
    pub fn from_env() -> Option<Self> {
        let provider_raw = std::env::var("KUBEGUARD_AI_PROVIDER").ok()?;
        let provider = match provider_raw.trim().to_ascii_lowercase().as_str() {
            "gemini" | "google" => AiProvider::Gemini,
            "openai" => AiProvider::OpenAi,
            "ollama" => AiProvider::Ollama,
            _ => return None,
        };
        let api_key = std::env::var("KUBEGUARD_AI_API_KEY")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());

        if matches!(provider, AiProvider::Gemini | AiProvider::OpenAi) && api_key.is_none() {
            return None;
        }

        let default_model = match provider {
            AiProvider::Gemini => "gemini-2.5-flash",
            AiProvider::OpenAi => "gpt-4o-mini",
            AiProvider::Ollama => "llama3.1",
        };
        let model = std::env::var("KUBEGUARD_AI_MODEL")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| default_model.to_string());

        let base_url = std::env::var("KUBEGUARD_AI_BASE_URL")
            .ok()
            .map(|v| v.trim().trim_end_matches('/').to_string())
            .filter(|v| !v.is_empty());

        Some(Self {
            provider,
            api_key,
            model,
            base_url,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiExplainResponse {
    pub provider: String,
    pub model: String,
    pub explanation: String,
    pub redacted_count: usize,
}

/// Redact sensitive tokens, Bearer headers, key=value secrets, and IPv4 addresses before LLM calls.
pub fn redact_sensitive(input: &str) -> (String, usize) {
    let mut count = 0usize;
    let mut out = input.to_string();

    let patterns: [(&str, &str); 4] = [
        (r"(?i)bearer\s+[A-Za-z0-9\-._~+/]+=*", "Bearer [REDACTED]"),
        (
            r"(?i)(password|token|secret|api[_-]?key)\s*[:=]\s*\S+",
            "$1=[REDACTED]",
        ),
        (
            r"\beyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b",
            "[REDACTED_JWT]",
        ),
        (r"\b(?:\d{1,3}\.){3}\d{1,3}\b", "[REDACTED_IP]"),
    ];

    for (pat, repl) in patterns {
        if let Ok(re) = Regex::new(pat) {
            let matches = re.find_iter(&out).count();
            if matches > 0 {
                count += matches;
                out = re.replace_all(&out, repl).to_string();
            }
        }
    }

    (out, count)
}

fn build_prompt(incident: &IncidentRecord, findings: &[&ErrorRecord]) -> (String, usize) {
    let mut raw = format!(
        "Incident: {}\nNamespace: {}\nSeverity: {:?}\nConfidence: {}%\n",
        incident.title,
        incident.namespace.as_deref().unwrap_or("cluster"),
        incident.severity,
        incident.confidence
    );
    if let Some(rc) = incident.root_cause_candidates.first() {
        raw.push_str(&format!(
            "Top Deterministic RCA ({}): {}\nExplanation: {}\nEvidence: {}\n",
            rc.rule_id,
            rc.summary,
            rc.explanation,
            rc.evidence.join(" | ")
        ));
    }
    for f in findings.iter().take(5) {
        raw.push_str(&format!(
            "\nFinding {}/{}: {}\n",
            f.resource_kind, f.resource_name, f.symptom
        ));
        if let Some(snip) = &f.log_snippet {
            let tail: Vec<&str> = snip.lines().take(10).collect();
            raw.push_str(&format!("Logs:\n{}\n", tail.join("\n")));
        }
    }

    let (redacted, count) = redact_sensitive(&raw);
    let prompt = format!(
        "You are a Senior Kubernetes SRE. Analyze this redacted cluster incident and provide:\n\
         1. Concise root-cause diagnosis\n\
         2. Exact kubectl verification commands\n\
         3. Minimal YAML/config patch to fix it.\n\n{redacted}"
    );
    (prompt, count)
}

pub async fn explain_incident(
    config: &AiConfig,
    incident: &IncidentRecord,
    findings: &[&ErrorRecord],
) -> Result<AiExplainResponse, String> {
    let (prompt, redacted_count) = build_prompt(incident, findings);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;

    let (provider_name, explanation) = match config.provider {
        AiProvider::Gemini => {
            let key = config.api_key.as_deref().unwrap_or_default();
            let base = config
                .base_url
                .as_deref()
                .unwrap_or("https://generativelanguage.googleapis.com");
            let url = format!(
                "{base}/v1beta/models/{}:generateContent?key={key}",
                config.model
            );
            let resp = client
                .post(url)
                .json(&json!({
                    "contents": [{ "parts": [{ "text": prompt }] }]
                }))
                .send()
                .await
                .map_err(|e| format!("Gemini request failed: {e}"))?;
            if !resp.status().is_success() {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                return Err(format!("Gemini API error ({status}): {body}"));
            }
            let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
            let text = body["candidates"][0]["content"]["parts"][0]["text"]
                .as_str()
                .unwrap_or("No explanation returned")
                .to_string();
            ("gemini".to_string(), text)
        }
        AiProvider::OpenAi => {
            let key = config.api_key.as_deref().unwrap_or_default();
            let base = config
                .base_url
                .as_deref()
                .unwrap_or("https://api.openai.com/v1");
            let url = format!("{base}/chat/completions");
            let resp = client
                .post(url)
                .bearer_auth(key)
                .json(&json!({
                    "model": config.model,
                    "messages": [{ "role": "user", "content": prompt }]
                }))
                .send()
                .await
                .map_err(|e| format!("OpenAI request failed: {e}"))?;
            if !resp.status().is_success() {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                return Err(format!("OpenAI API error ({status}): {body}"));
            }
            let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
            let text = body["choices"][0]["message"]["content"]
                .as_str()
                .unwrap_or("No explanation returned")
                .to_string();
            ("openai".to_string(), text)
        }
        AiProvider::Ollama => {
            let base = config
                .base_url
                .as_deref()
                .unwrap_or("http://127.0.0.1:11434");
            let url = format!("{base}/api/generate");
            let resp = client
                .post(url)
                .json(&json!({
                    "model": config.model,
                    "prompt": prompt,
                    "stream": false
                }))
                .send()
                .await
                .map_err(|e| format!("Ollama request failed: {e}"))?;
            if !resp.status().is_success() {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                return Err(format!("Ollama API error ({status}): {body}"));
            }
            let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
            let text = body["response"]
                .as_str()
                .unwrap_or("No explanation returned")
                .to_string();
            ("ollama".to_string(), text)
        }
    };

    Ok(AiExplainResponse {
        provider: provider_name,
        model: config.model.clone(),
        explanation,
        redacted_count,
    })
}
