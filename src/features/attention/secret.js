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

const match = (value) => {
  const lower = value.toLowerCase()
  return SECRET_PATTERNS.find((pattern) => lower.includes(pattern)) ?? null
}

/**
 * The matched pattern, or null. Only the first input field that says anything
 * is read. OpenCode sends no input: `request.resources` lists what it touches.
 */
export function secretTarget(toolName, input, request = null) {
  if (!READING.has(toolName)) return null
  const fields = input && typeof input === 'object' ? input : {}
  const value = FIELDS.map((field) => fields[field]).find((each) => typeof each === 'string' && each)
  if (value) return match(value)
  const resources = Array.isArray(request?.resources) ? request.resources : []
  return resources.filter((each) => typeof each === 'string').map(match).find(Boolean) ?? null
}
