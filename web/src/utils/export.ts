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

export function stripAnsi(text: string): string {
  // eslint-disable-next-line no-control-regex
  return text.replace(/\u001b\[[0-9;]*[a-zA-Z]/g, '')
}

export async function copyToClipboard(text: string): Promise<boolean> {
  if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(text)
      return true
    } catch {
      // Fall through to execCommand fallback for non-HTTPS contexts
    }
  }

  try {
    const textarea = document.createElement('textarea')
    textarea.value = text
    textarea.setAttribute('readonly', '')
    textarea.style.position = 'fixed'
    textarea.style.left = '-9999px'
    document.body.appendChild(textarea)
    textarea.select()
    const ok = document.execCommand('copy')
    document.body.removeChild(textarea)
    return ok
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
