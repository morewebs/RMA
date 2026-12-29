// The files of one computer, over the console's connection to it.

import { errorCopy } from '../../error-copy.js'
import { linkAbort } from '../../api/daemon.js'

export const PART = 1024 * 1024
const PART_MS = 120_000
const SEARCH_MS = 30_000
const POLL_MS = 500

const query = (values) => new URLSearchParams(Object.entries(values).filter(([, value]) => value !== null && value !== undefined).map(([key, value]) => [key, String(value)]))

/** A computer whose RMA is older than the file manager. */
export function tooOld(err) {
  if (err?.code) return false
  return err?.status === 404 || err?.status === 405 || (err?.status === 403 && /not available to your other devices/i.test(err.message ?? ''))
}

/** Whether asking again later can help: nothing answered, or something between did. */
const LOST_FILE = ['AbortError', 'NotReadableError', 'NotFoundError']
export const isAway = (err) => !LOST_FILE.includes(err?.name) && !err?.code && (!err?.status || [408, 425, 429, 502, 503, 504].includes(err.status))

/** The daemon's words when this device itself has no connection. */
const CUT_OFF = /^this device is offline$/i

/** What went wrong, for a person. A coded answer is already a sentence about their files. */
export function fileProblem(err, machineName = null) {
  if (err?.code === 'key-changed') return `${machineName ?? 'That machine'} has a new key, so nothing connects to it.`
  if (err?.code === 'not-yours') return `${machineName ?? 'That machine'} is no longer in your account.`
  if (CUT_OFF.test(err?.message ?? '')) return 'This device is not connected to your machines.'
  if (err?.code && err?.status && err.message) return err.message
  // A machine's own name stays as it is written; `this computer` begins a sentence here.
  if (machineName && isAway(err)) return `${machineName.replace(/^(this|its) /, (word) => word[0].toUpperCase() + word.slice(1))} does not answer.`
  return errorCopy(err)
}

const rest = (ms, signal) => new Promise((resolve, reject) => {
  if (signal?.aborted) return reject(signal.reason)
  const stop = () => { clearTimeout(timer); reject(signal.reason) }
  const timer = setTimeout(() => { signal?.removeEventListener('abort', stop); resolve() }, ms)
  signal?.addEventListener('abort', stop, { once: true })
})

export function filesClient(api) {
  const at = (route, values) => `/machine/files/${route}${values ? `?${query(values)}` : ''}`
  const ask = (route, values, options) => api.call('GET', at(route, values), null, options)

  async function raw(method, path, bytes, signal) {
    const linked = linkAbort({ timeoutMs: PART_MS, signal })
    try {
      const response = await api.fetch(`${api.url}${api.prefix}${path}`, {
        method,
        headers: { Authorization: `Bearer ${api.token}`, ...(bytes ? { 'Content-Type': 'application/octet-stream' } : {}) },
        ...(bytes ? { body: bytes } : {}),
        signal: linked.signal ?? undefined,
      })
      if (response.ok) return bytes ? JSON.parse(await response.text()) : new Uint8Array(await response.arrayBuffer())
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

  // What may take long goes on over there; `onProgress` hears how far it is.
  async function work(method, route, body, { signal = null, onProgress = null } = {}) {
    let answer = await api.call(method, at(route), body)
    let misses = 0
    while (answer?.done === false) {
      onProgress?.(answer)
      const { work: id } = answer
      try {
        await rest(POLL_MS, signal)
      } catch (err) {
        await api.call('DELETE', at(`work/${id}`)).catch(() => {})
        throw err
      }
      try {
        answer = await ask(`work/${id}`)
        misses = 0
      } catch (err) {
        misses += 1
        if (!isAway(err) || misses > 60) throw err
      }
    }
    return answer
  }

  return {
    places: (options) => ask('places', null, options).then((answer) => answer.places),
    list: (path, options) => ask('list', { path }, options),
    about: (path, options) => ask('about', { path }, options),
    text: (path, options) => ask('text', { path }, { timeoutMs: SEARCH_MS, ...options }),
    save: (path, content, stamp = null) => api.call('PUT', at('text'), { path, content, ...(stamp ? { stamp } : {}) }, { timeoutMs: SEARCH_MS }),
    find: (folder, words, text, options) => ask('find', { folder, query: words, text }, { timeoutMs: SEARCH_MS, ...options }),
    changes: (folder, options) => ask('changes', { folder }, options),
    create: (folder, name, kind) => api.call('POST', at('create'), { folder, name, kind }).then((answer) => answer.path),
    rename: (path, name) => api.call('POST', at('rename'), { path, name }).then((answer) => answer.path),
    copy: (paths, folder, options) => work('POST', 'copy', { paths, folder }, options),
    move: (paths, folder, options) => work('POST', 'move', { paths, folder }, options),
    remove: (paths, forGood = false, options = {}) => work('POST', 'delete', { paths, for_good: forGood }, options),
    bin: (options) => ask('bin', null, options).then((answer) => answer.binned),
    emptyBin: (options) => work('DELETE', 'bin', undefined, options),
    restore: (id, options) => work('POST', `bin/${encodeURIComponent(id)}/restore`, {}, options),
    /** Up to 1 MB of a file. `modifiedMs` refuses the parts of two different files. */
    read: (path, from, size, modifiedMs, signal) => raw('GET', at('read', { path, from, size, modified_ms: modifiedMs }), null, signal),
    received: (path, id, options) => ask('upload', { path, id }, options).then((answer) => answer.received),
    send: (path, id, from, total, replace, bytes, signal) => raw('PUT', at('upload', { path, id, from, total, replace }), bytes, signal).then((answer) => answer.whole),
    giveUp: (path, id) => api.call('DELETE', at('upload', { path, id })),
  }
}

/** A whole file, in parts. `limit` refuses one that is too large to hold. */
export async function readWhole(client, { path, size, modified_ms: modified }, { signal = null, onPart = null } = {}) {
  const parts = []
  let got = 0
  while (got < size) {
    const part = await client.read(path, got, Math.min(PART, size - got), modified, signal)
    if (!part.length) throw new Error('The file ended early')
    parts.push(part)
    got += part.length
    onPart?.(got)
  }
  return parts
}
