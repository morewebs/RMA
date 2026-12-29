// A teammate's chat on the web: the page seals the question for the
// computer that runs the chat and opens its answer, as the daemon does for the
// apps. The Cloud in between passes on bytes it cannot read.

import wasmUrl from '../peer/openremote-webpeer.wasm?url'
import { base64url, idBytes } from '../peer/index.js'
import { loadWasm, randomKey } from '../peer/wasm.js'
import { accountFetch } from './account-session.js'

const ANSWER_WITHIN = 40_000

let loading = null
const sealer = () => {
  loading ??= loadWasm(wasmUrl).catch((error) => {
    loading = null
    throw error
  })
  return loading
}

const keyBytes = (key) =>
  Uint8Array.from(atob(key.replace(/-/g, '+').replace(/_/g, '/')), (letter) => letter.charCodeAt(0))

const refusal = (status, code, message) => Object.assign(new Error(message), { status, code })

/** `way` is 'read', or 'act' for a chat that is handed to this account. */
export async function webAskShare(target, team, share, question, signal, { way = 'read', wasm = null, send = accountFetch } = {}) {
  const box = wasm ?? await sealer()
  // A key for this question alone: the Cloud says whose it is.
  const handle = box.newPeer(randomKey())
  let sealed
  try {
    sealed = box.askShare(handle, keyBytes(share.key), idBytes(share.id), new TextEncoder().encode(JSON.stringify(question)))
  } catch (error) {
    box.dropShare(handle)
    throw error
  }
  let answer
  try {
    const timeout = AbortSignal.timeout(ANSWER_WITHIN)
    const response = await send(target, `/teams/${encodeURIComponent(team)}/shares/${encodeURIComponent(share.id)}/${way}`, {
      method: 'POST',
      body: { key: base64url(box.pub(handle)), payload: base64url(sealed) },
      signal: signal ? AbortSignal.any([signal, timeout]) : timeout,
    })
    if (!response.ok) {
      const said = await response.json().catch(() => null)
      throw refusal(response.status, said?.error ?? 'refused', said?.message ?? (way === 'act' ? 'That did not work.' : 'The chat could not be read.'))
    }
    answer = new Uint8Array(await response.arrayBuffer())
  } catch (error) {
    box.dropShare(handle)
    throw error
  }
  let opened
  try {
    opened = JSON.parse(new TextDecoder().decode(box.openShare(handle, answer)))
  } catch {
    throw refusal(502, 'unreadable', 'The answer could not be read. Try again.')
  }
  return opened
}
