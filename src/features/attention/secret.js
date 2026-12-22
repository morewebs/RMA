// Which requests touch something that looks like a secret. A plain lowercase
// substring match, deliberately broad: `.envrc` counts, and a command that
// only prints a file called `secrets.md` counts.

export const SECRET_PATTERNS = Object.freeze([
  '.env', 'secret', 'credential', 'password', '.pem', '.key',
  'private_key', 'api_key', 'keychain', '.netrc', '.pgpass',
])

// The tools that read, by each App's own name for them.
const READING = new Set([
  'Read', 'Bash', 'Grep', 'Glob', 'read_file', 'read', 'bash', 'commandExecution', 'view_file', 'run_command',
])
const FIELDS = ['file_path', 'path', 'command', 'pattern', 'AbsolutePath', 'CommandLine']

/** The matched pattern, or null. Only the first field that says anything is read. */
export function secretTarget(toolName, input) {
  if (!READING.has(toolName) || !input || typeof input !== 'object') return null
  const value = FIELDS.map((field) => input[field]).find((each) => typeof each === 'string' && each)
  if (!value) return null
  const lower = value.toLowerCase()
  return SECRET_PATTERNS.find((pattern) => lower.includes(pattern)) ?? null
}
