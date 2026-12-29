// Bytes to and from a daemon, where `api.call` speaks JSON.

import { linkAbort } from './daemon.js'

/** The answer's bytes. A refusal is thrown with its `status` and `code`. */
export async function callBytes(api, method, path, { bytes = null, timeoutMs, signal = null }) {
  const linked = linkAbort({ timeoutMs, signal })
  try {
    const response = await api.fetch(`${api.url}${api.prefix}${path}`, {
      method,
      headers: { Authorization: `Bearer ${api.token}`, ...(bytes ? { 'Content-Type': 'application/octet-stream' } : {}) },
      ...(bytes ? { body: bytes } : {}),
      signal: linked.signal ?? undefined,
    })
    if (response.ok) return new Uint8Array(await response.arrayBuffer())
    const said = await response.text().then((text) => JSON.parse(text)).catch(() => null)
    const error = new Error(said?.error ?? `HTTP ${response.status}`)
    error.status = response.status
    if (typeof said?.code === 'string') error.code = said.code
    throw error
  } catch (err) {
    if (signal?.aborted) throw signal.reason ?? err
    if (linked.timedOut) throw new Error('The machine did not answer in time')
    throw err
  } finally {
    linked.detach()
  }
}
