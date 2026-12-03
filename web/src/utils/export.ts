import type { ErrorRecord } from '../types'

export function formatErrorMarkdown(err: ErrorRecord): string {
  const ns = err.namespace ?? 'cluster'
  const lines: string[] = [
    `### [${err.severity}] ${err.resourceKind}/${err.resourceName} (${ns})`,
    `- **Component:** ${err.component}`,
    `- **Timestamp:** \`${err.timestamp}\``,
    `- **Symptom:** ${err.symptom}`,
  ]

  if (err.events.length > 0) {
    lines.push('', '**Recent Events:**')
    for (const ev of err.events) {
      lines.push(`- \`${ev.reason}\` (${ev.eventType ?? 'Normal'}): ${ev.message}`)
    }
  }

  if (err.logSnippet) {
    lines.push('', '**Log Snippet:**', '```text', err.logSnippet, '```')
  }

  if (err.suggestedCommands.length > 0) {
    lines.push('', '**Suggested Commands:**', '```bash', ...err.suggestedCommands, '```')
  }

  return lines.join('\n')
}

export async function copyToClipboard(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text)
    return true
  } catch {
    return false
  }
}

export function downloadFile(content: string, filename: string, mimeType: string) {
  const blob = new Blob([content], { type: mimeType })
  const url = URL.createObjectURL(blob)
  const a = document.createElement('a')
  a.href = url
  a.download = filename
  a.click()
  URL.revokeObjectURL(url)
}
