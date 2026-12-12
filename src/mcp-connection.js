import { consoleError } from './error-copy.js'

// Split without a shell. In particular, backslashes in Windows paths are literal.
export function splitArgs(text = '') {
  const args = []
  let quote = '', word = '', started = false
  for (const ch of text) {
    if (!quote && /\s/.test(ch)) {
      if (started) args.push(word)
      word = ''
      started = false
      continue
    }
    started = true
    if (quote === ch) quote = ''
    else if (!quote && (ch === '"' || ch === "'")) quote = ch
    else word += ch
  }
  if (quote) throw consoleError('Close the quotation mark in Arguments.')
  if (started) args.push(word)
  return args
}

export function connection(d) {
  const local = d.transport === 'stdio'
  if (!local) {
    const url = URL.canParse(d.url) && new URL(d.url)
    if (!url || !['http:', 'https:'].includes(url.protocol) || url.username || url.password || url.hash || url.search)
      throw consoleError('Use an HTTP or HTTPS URL without credentials, query or fragment. Put keys in headers.')
  }
  const timeout = Number(d.timeout || 30000)
  if (!Number.isInteger(timeout) || timeout < 1 || timeout > 3600000)
    throw consoleError('Use a timeout between 1 and 3,600,000 ms.')
  const pairs = []
  const names = new Set()
  for (const [key, value] of (local ? d.env : d.headers) ?? []) {
    const name = key.trim()
    if (!name && !value) continue
    if (!value) throw consoleError('Enter a value for each row or remove unused rows.')
    if (!(local ? /^[a-zA-Z_]\w*$/ : /^[\w!#$%&'*+.^`|~-]+$/).test(name))
      throw consoleError(local ? 'Enter a valid variable name.' : 'Enter a valid header name.')
    if (names.has(name.toLowerCase())) throw consoleError(`Remove the duplicate ${name}.`)
    names.add(name.toLowerCase())
    pairs.push([name, value])
  }
  return {
    transport: d.transport, args: local ? splitArgs(d.args) : [], values: Object.fromEntries(pairs),
    protocol: d.transport === 'sse' ? undefined : d.protocol || undefined,
    timeout_ms: timeout, share: !!d.share, project: d.scope === 'machine' ? undefined : d.project,
    publish: d.scope === 'project',
  }
}

// A repo file is a suggestion to review, never a launch profile. Ignore any
// supplied credentials, machine, or project id; those belong to this user.
export function templateDraft(data) {
  const c = data?.connection
  const strings = list => Array.isArray(list) && list.every(v => typeof v === 'string')
  if (!['stdio', 'http', 'sse'].includes(c?.transport) || !strings(c.args) || !strings(data.required)
      || typeof data.name !== 'string' || typeof data.command !== 'string'
      || (c.protocol != null && typeof c.protocol !== 'string'))
    throw consoleError('Choose an RMA server template from .openremote/mcp.')
  const local = c.transport === 'stdio'
  const rows = data.required.map(key => [key, ''])
  return {
    name: data.name, detail: typeof data.detail === 'string' ? data.detail : '',
    transport: c.transport, scope: 'project_local', share: c.share === true,
    timeout: Number.isInteger(c.timeout_ms) ? String(c.timeout_ms) : '', protocol: c.protocol || '',
    command: local ? data.command : '', url: local ? '' : data.command,
    args: c.args.map(arg => `"${arg.replaceAll('"', `"'"'"`)}"`).join(' '),
    env: local ? rows : [], headers: local ? [] : rows,
  }
}
