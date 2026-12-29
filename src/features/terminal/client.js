// The terminals of one computer, over the console's connection to it.

import { callBytes } from '../../api/bytes.js'

const ASK_MS = 10_000
const LINE = 10

/** An answer about the screen: a line of JSON, then the output as it is. */
export function parseOutput(answer) {
  const end = answer.indexOf(LINE)
  if (end < 0) throw new Error('The answer was cut short')
  return { head: JSON.parse(new TextDecoder().decode(answer.subarray(0, end))), bytes: answer.subarray(end + 1) }
}

export function terminalsClient(api) {
  const at = (id, route, values) => {
    const known = Object.entries(values ?? {}).filter(([, value]) => value !== null && value !== undefined)
    const query = known.length ? `?${new URLSearchParams(known.map(([key, value]) => [key, String(value)]))}` : ''
    return `/machine/terminals/${encodeURIComponent(id)}${route}${query}`
  }
  return {
    list: (options) => api.call('GET', '/machine/terminals', null, options),
    open: ({ folder = null, shell = null, cols, rows }) => api.call('POST', '/machine/terminals', { ...(folder ? { folder } : {}), ...(shell ? { shell } : {}), cols, rows }),
    close: (id) => api.call('DELETE', at(id, '')),
    /** Answers with the `about` from which the size holds. */
    resize: (id, cols, rows) => api.call('PUT', at(id, '/size'), { cols, rows }).then((answer) => answer.about),
    output: (id, { from, about, waitMs = 0, most }, signal) => callBytes(api, 'GET', at(id, '/output', { from, about, wait_ms: waitMs, most }), { timeoutMs: waitMs + ASK_MS, signal }).then(parseOutput),
    input: (id, { writer, number, from, about }, bytes, signal) => callBytes(api, 'POST', at(id, '/input', { writer, number, from, about }), { bytes, timeoutMs: ASK_MS, signal }).then(parseOutput),
  }
}
