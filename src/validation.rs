use regex::Regex;
use tracing::warn;

use crate::{
    crd::SystemMonitorSpec,
    error::{KubeGuardError, Result},
};

pub const MIN_SCAN_INTERVAL_SECS: i64 = 5;
pub const MAX_SCAN_INTERVAL_SECS: i64 = 3600;
pub const MIN_TAIL_LINES: i64 = 1;
pub const MAX_TAIL_LINES: i64 = 2000;
pub const MIN_CONCURRENCY: usize = 1;
pub const MAX_CONCURRENCY: usize = 32;
pub const MAX_LOG_PATTERNS: usize = 50;
pub const MAX_LOG_SNIPPET_BYTES: usize = 16 * 1024;
pub const MAX_API_LOG_BYTES: usize = 256 * 1024;

/// Validate a Kubernetes selector value (kind, name, namespace) to prevent field-selector injection.
pub fn is_valid_selector_value(val: &str) -> bool {
    !val.is_empty()
        && val.len() <= 253
        && val
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Validate a namespace selector entry (`*` or DNS-1123 label).
pub fn is_valid_namespace_selector(ns: &str) -> bool {
    if ns == "*" {
        return true;
    }
    !ns.is_empty()
        && ns.len() <= 63
        && !ns.starts_with('-')
        && !ns.ends_with('-')
        && ns
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Validate a `SystemMonitorSpec` and return normalized, bounded parameters or a validation error.
pub fn validate_monitor_spec(spec: &SystemMonitorSpec) -> Result<()> {
    if spec.scan_interval_seconds < MIN_SCAN_INTERVAL_SECS
        || spec.scan_interval_seconds > MAX_SCAN_INTERVAL_SECS
    {
        return Err(KubeGuardError::Validation(format!(
            "scanIntervalSeconds must be between {MIN_SCAN_INTERVAL_SECS} and {MAX_SCAN_INTERVAL_SECS}, got {}",
            spec.scan_interval_seconds
        )));
    }

    if spec.log_config.tail_lines < MIN_TAIL_LINES || spec.log_config.tail_lines > MAX_TAIL_LINES {
        return Err(KubeGuardError::Validation(format!(
            "logConfig.tailLines must be between {MIN_TAIL_LINES} and {MAX_TAIL_LINES}, got {}",
            spec.log_config.tail_lines
        )));
    }

    if let Some(conc) = spec.log_config.concurrency {
        if conc < MIN_CONCURRENCY as i32 || conc > MAX_CONCURRENCY as i32 {
            return Err(KubeGuardError::Validation(format!(
                "logConfig.concurrency must be between {MIN_CONCURRENCY} and {MAX_CONCURRENCY}, got {conc}"
            )));
        }
    }

    if spec.log_config.patterns.len() > MAX_LOG_PATTERNS {
        return Err(KubeGuardError::Validation(format!(
            "logConfig.patterns exceeds max {MAX_LOG_PATTERNS} patterns"
        )));
    }

    for ns in &spec.namespaces {
        if !is_valid_namespace_selector(ns) {
            return Err(KubeGuardError::Validation(format!(
                "Invalid namespace selector '{ns}'"
            )));
        }
    }

    for pat in &spec.log_config.patterns {
        if pat.len() > 512 {
            return Err(KubeGuardError::Validation(
                "Regex pattern exceeds 512 characters".to_string(),
            ));
        }
        Regex::new(pat).map_err(|e| {
            KubeGuardError::Validation(format!("Invalid regex pattern '{pat}': {e}"))
        })?;
    }

    Ok(())
}

/// Clamp and normalize a `SystemMonitorSpec` for safe runtime execution even if an unvalidated CR exists.
pub fn normalize_monitor_spec(spec: &SystemMonitorSpec) -> SystemMonitorSpec {
    let mut out = spec.clone();
    out.scan_interval_seconds = out
        .scan_interval_seconds
        .clamp(MIN_SCAN_INTERVAL_SECS, MAX_SCAN_INTERVAL_SECS);
    out.log_config.tail_lines = out
        .log_config
        .tail_lines
        .clamp(MIN_TAIL_LINES, MAX_TAIL_LINES);
    out.log_config.concurrency = Some(
        out.log_config
            .concurrency
            .unwrap_or(8)
            .clamp(MIN_CONCURRENCY as i32, MAX_CONCURRENCY as i32),
    );
    out.namespaces.retain(|ns| is_valid_namespace_selector(ns));
    if out.namespaces.is_empty() {
        out.namespaces.push("*".to_string());
    }
    out
}

/// Compile regex patterns from `LogConfig`, skipping invalid patterns with a warning.
pub fn compile_log_patterns(patterns: &[String]) -> Vec<Regex> {
    patterns
        .iter()
        .take(MAX_LOG_PATTERNS)
        .filter_map(|pat| match Regex::new(pat) {
            Ok(re) => Some(re),
            Err(err) => {
                warn!(pattern = %pat, error = %err, "Ignoring invalid log regex pattern");
                None
            }
        })
        .collect()
}

/// Truncate a string safely on UTF-8 boundaries to `max_bytes`.
pub fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = s[..end].to_string();
    out.push_str("\n...[truncated]");
    out
}
