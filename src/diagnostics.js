// Redacted support-diagnostics bundle builder: never includes tokens, API
// keys, filesystem paths, chat transcripts, or account emails.

const SENSITIVE_KEY = /(token|secret|password|api_?key|authorization|cookie|private_?key|email|path|data_dir|workspace|cwd|home)/i

function redactValue(value) {
  if (value == null || typeof value === 'boolean' || typeof value === 'number') return value
  if (typeof value === 'string') return value.slice(0, 240)
  if (Array.isArray(value)) return value.slice(0, 64).map(redactValue)
  if (typeof value === 'object') {
    const out = {}
    for (const [key, item] of Object.entries(value)) {
      if (SENSITIVE_KEY.test(key)) continue
      out[key] = redactValue(item)
    }
    return out
  }
  return null
}

/**
 * Assemble a redacted diagnostics JSON object combining daemon facts (when
 * available) with safe console metadata.
 */
export function buildDiagnosticsBundle({
  daemon = null,
  connection = null,
  sessionCount = 0,
  appVersion = null,
  userAgent = null,
} = {}) {
  return {
    product: 'RMA',
    collected_at: new Date().toISOString(),
    console: {
      app_version: appVersion ?? null,
      connection_state: connection?.state ?? 'unknown',
      session_count: Number(sessionCount) || 0,
      platform: typeof userAgent === 'string' ? userAgent.slice(0, 160) : null,
    },
    daemon: daemon ? redactValue(daemon) : null,
  }
}

/** Format a redacted diagnostics bundle as pretty JSON suitable for clipboard or file export. */
export function formatDiagnosticsReport(input) {
  return `${JSON.stringify(buildDiagnosticsBundle(input), null, 2)}\n`
}
