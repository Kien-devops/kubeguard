use std::fmt::Write;

use crate::models::ErrorRecord;

/// Render a list of `ErrorRecord`s into a clean, copy-pasteable Markdown report.
pub fn render_markdown_report(errors: &[ErrorRecord]) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# KubeGuard System Error Report\n");
    let _ = writeln!(out, "- **Total Active Errors:** {}", errors.len());

    if errors.is_empty() {
        let _ = writeln!(out, "\nAll monitored Kubernetes components are healthy.");
        return out;
    }

    let _ = writeln!(out, "\n## Summary\n");
    let _ = writeln!(
        out,
        "| Severity | Component | Resource | Namespace | Symptom |"
    );
    let _ = writeln!(out, "| :--- | :--- | :--- | :--- | :--- |");
    for err in errors {
        let ns = err.namespace.as_deref().unwrap_or("cluster");
        let _ = writeln!(
            out,
            "| {:?} | {:?} | {}/{} | {} | {} |",
            err.severity,
            err.component,
            err.resource_kind,
            err.resource_name,
            ns,
            err.symptom.replace('|', "\\|")
        );
    }

    let _ = writeln!(out, "\n## Detailed Error Records");
    for err in errors {
        let ns = err.namespace.as_deref().unwrap_or("cluster");
        let _ = writeln!(
            out,
            "\n### [{:?}] {}/{} ({})",
            err.severity, err.resource_kind, err.resource_name, ns
        );
        let _ = writeln!(out, "- **Component:** {:?}", err.component);
        let _ = writeln!(out, "- **Timestamp:** `{}`", err.timestamp);
        let _ = writeln!(out, "- **Symptom:** {}", err.symptom);

        if !err.events.is_empty() {
            let _ = writeln!(out, "\n**Recent Events:**");
            for ev in &err.events {
                let _ = writeln!(
                    out,
                    "- `{}` ({}): {}",
                    ev.reason,
                    ev.event_type.as_deref().unwrap_or("Normal"),
                    ev.message
                );
            }
        }

        if let Some(snippet) = &err.log_snippet {
            let _ = writeln!(out, "\n**Log Snippet:**\n```text\n{snippet}\n```");
        }

        if !err.suggested_commands.is_empty() {
            let _ = writeln!(out, "\n**Suggested Commands:**\n```bash");
            for cmd in &err.suggested_commands {
                let _ = writeln!(out, "{cmd}");
            }
            let _ = writeln!(out, "```");
        }
    }

    out
}
