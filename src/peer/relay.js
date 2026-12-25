// The relay socket a browser may open, and the small request layer over it.
//
// A browser's WebSocket cannot set an Authorization header, so the device
// credential travels in the subprotocol (`cred.<credential>`); the gateway
// accepts it there as well as in the header the daemons send, and echoes the
// selected subprotocol back. Text frames are the relay's control messages;
// binary frames are `[16-byte destination][payload]` and, coming in, their
// destination becomes the sender's id.
//
// Nothing here decrypts: a payload goes to and comes from the wasm link, which
// is where every protocol byte is handled. The one rule this file must keep
// straight is which payloads are sealed: a handshake (1 and 2) and a nudge (4)
// travel as they are, because there is no link yet to seal them with, and only
// a request frame (3) is sealed.

import { Rpc, shaped } from './rpc.js'

export const CLOSE_REPLACED = 4001
export const CLOSE_REVOKED = 4003
export const CLOSE_ROTATED = 4005

const HS1 = 1
const HS2 = 2
const MSG = 3
const NUDGE = 4

/** How long one device gets to answer a handshake before the caller is told. */
export const LINK_TIMEOUT_MS = 12000
/** How long one handshake or nudge is given before the next try. */
const ATTEMPT_MS = 4000
/** A nudge this soon after a link came up was sent before it did. */
const NUDGE_CROSSING_MS = 2000

/** A socket to the account's relay, authenticating with the credential. */
export function openRelay({ api, credential }) {
  const url = `${api.replace(/^http/, 'ws').replace(/\/+$/, '')}/v1/openremote/relay`
  const socket = new WebSocket(url, [`cred.${credential}`])
  socket.binaryType = 'arraybuffer'
  return socket
}

/**
 * One browser device as a peer on the mesh: its own wasm handle, the socket,
 * and the calls the console makes. `events` is called with what happened so the
 * caller can show presence and device changes; `openSocket` is the transport,
 * injectable so a test can wire two peers to each other without a network.
 */
export class WebPeer {
  constructor({ api, wasm, handle, privateKey = null, deviceId, accountId, credential, events = () => {}, openSocket = openRelay, now = Date.now, attemptMs = ATTEMPT_MS }) {
    this.api = api
    this.wasm = wasm
    this.handle = handle
    this.privateKey = privateKey ? Uint8Array.from(privateKey) : null
    this.deviceId = deviceId
    this.accountId = accountId
    this.credential = credential
    this.events = events
    this.openSocket = openSocket
    this.now = now
    this.attemptMs = attemptMs
    this.peers = new Map() // device id text -> public key bytes
    this.peerHandles = new Map() // device id text -> dedicated wasm handle
    this.links = new Map() // device id text -> 'up'
    this.linkedAt = new Map() // device id text -> when it came up
    this.rpc = new Map() // device id text -> Rpc
    this.waiting = new Map() // device id text -> { resolve, reject, timer }
    this.socket = null
    this.connecting = null
    this.explicitClose = false
    this.revoked = false
    // Devices this side is mid-handshake with: one attempt per peer at a time,
    // because a second one throws away the handshake the first is waiting for.
    this.linking = new Set()
  }

  /** Each remote peer gets its own WASM link handle when privateKey is present,
   *  preventing concurrent handshakes across machines from clobbering one link. */
  handleFor(peer) {
    if (!this.privateKey) return this.handle
    let handle = this.peerHandles.get(peer)
    if (!handle) {
      handle = this.wasm.newPeer(this.privateKey)
      if (!handle) throw new Error('this browser\'s device key is not a usable key')
      this.peerHandles.set(peer, handle)
    }
    return handle
  }

  /** Opens the socket and starts answering its control frames. */
  connect() {
    if (this.socket && this.socket.readyState === 1) return Promise.resolve()
    if (this.connecting) return this.connecting
    this.explicitClose = false
    let pending = null
    const promise = new Promise((resolve, reject) => {
      let settled = false
      const done = (err) => {
        if (settled) return
        settled = true
        if (pending && this.connecting === pending) this.connecting = null
        if (err) reject(err)
        else resolve()
      }
      const socket = this.openSocket({ api: this.api, credential: this.credential })
      this.socket = socket
      socket.onerror = () => done(new Error('the relay socket failed'))
      socket.onclose = (event) => {
        if (this.socket === socket) this.socket = null
        done(new Error('the relay closed'))
        this.closed(event)
      }
      // A test transport may already be open; the real one is not.
      if (typeof socket.readyState === 'number' && socket.readyState === 1) done(null)
      else socket.onopen = () => done(null)
      socket.onmessage = (event) => this.onMessage(event.data)
    })
    if (!this.socket || this.socket.readyState !== 1) {
      pending = promise
      this.connecting = promise
    }
    return promise
  }

  /** The socket went away: nothing can be answered on it any more. */
  closed(event = {}) {
    this.links.clear()
    this.linking.clear()
    this.linkedAt.clear()
    for (const peer of [...this.waiting.keys()]) this.refuse(peer, new Error('the relay closed'))
    for (const rpc of this.rpc.values()) {
      if (typeof rpc.abortAll === 'function') rpc.abortAll('the relay closed')
    }
    if (event.code === CLOSE_REVOKED) this.revoked = true
    this.events({ type: 'closed', code: event.code ?? 0, reason: event.reason ?? '' })
  }

  /** Everything not addressed to this peer's own id is the relay talking. */
  onMessage(data) {
    if (typeof data === 'string') {
      this.onControl(safeJson(data))
      return
    }
    const bytes = new Uint8Array(data)
    if (bytes.length < 17) return
    // The relay carries a device id as its 16 bytes; every map in this class
    // is keyed by the text form the registry uses, so a frame names the same
    // device as `knowDevices` did.
    const from = uuidOf(bytes.subarray(0, 16))
    this.plaintext(from, bytes.subarray(16))
  }

  /** The relay's text protocol: hello, presence, devices_changed, revoked,
   *  undeliverable, error. */
  onControl(message) {
    if (!message) return
    switch (message.type) {
      case 'hello':
        for (const id of message.online ?? []) this.events({ type: 'presence', id, online: true })
        break
      case 'presence':
        if (!message.online) this.gone(message.device_id)
        this.events({ type: 'presence', id: message.device_id, online: Boolean(message.online) })
        break
      case 'devices_changed':
        // The device list moved: the caller reloads it, the relay does not
        // carry the keys (it never sees them).
        this.events({ type: 'devices_changed' })
        break
      case 'revoked':
        this.revoked = true
        this.events({ type: 'revoked' })
        break
      case 'undeliverable':
        this.gone(message.peer)
        this.events({ type: 'undeliverable', id: message.peer })
        break
      case 'error':
        this.events({ type: 'error', message: String(message.error ?? message.message ?? '') })
        break
      default:
        break
    }
  }

  /** A device left the relay: nothing sent to it now arrives. */
  gone(peer) {
    this.unlink(peer, 'that device is not online')
    this.refuse(peer, new Error('that device is not online'))
  }

  /** Forgets the link to `peer`, and ends the calls that were riding it. */
  unlink(peer, why) {
    this.links.delete(peer)
    this.linkedAt.delete(peer)
    this.linking.delete(peer)
    const rpc = this.rpc.get(peer)
    if (typeof rpc?.abortAll === 'function') rpc.abortAll(why)
  }

  /** A payload from one peer: a handshake step, or a request frame. */
  plaintext(from, payload) {
    const kind = payload[0]
    if (kind === HS1) {
      // A handshake from a peer this side did not start: answer it, if the
      // peer's public key is known from the registry. The answer travels
      // unsealed, because this is what makes a link exist.
      const key = this.peers.get(from)
      if (!key) return
      // Both sides started at once: the lower id's handshake stands, and the
      // other side answers it.
      if (this.linking.has(from) && this.before(from)) return
      let hs2
      try {
        hs2 = this.wasm.respond(this.handleFor(from), key, this.accountId, idBytes(this.deviceId), idBytes(from), payload)
      } catch {
        return
      }
      // A new handshake means the peer started over: calls on the old link
      // will not be answered.
      if (this.links.get(from) === 'up') this.unlink(from, 'the link was renewed')
      this.send(from, hs2)
      this.up(from)
      return
    }
    if (kind === HS2) {
      let up = false
      try {
        up = this.wasm.complete(this.handleFor(from), payload)
      } catch {
        up = false
      }
      // A stale answer to a handshake that has been replaced is not a link:
      // reporting one here would leave every later request sealed onto nothing.
      if (up) this.up(from)
      return
    }
    if (kind === NUDGE) {
      // The higher id asks the lower one to start. Answering means starting,
      // and only the side that is meant to initiate may do so; a nudge that
      // arrives while that handshake is already under way changes nothing.
      if (!this.before(from)) return
      // The peer has no link. If this side has one, the peer's reconnect went
      // unnoticed here, and nothing sent on that link arrives any more.
      if (this.links.get(from) === 'up') {
        if (this.now() - (this.linkedAt.get(from) ?? 0) < NUDGE_CROSSING_MS) return
        this.unlink(from, 'the link was lost')
      }
      this.relink(from)
      return
    }
    if (this.links.get(from) !== 'up') {
      // The peer still believes in a link this side lost. Ask for a new one.
      this.relink(from)
      return
    }
    // A request frame is the only payload the link seals, so this is the one
    // place the socket opens anything.
    let opened
    try {
      opened = this.wasm.open(this.handleFor(from), payload)
    } catch {
      // A frame this link cannot open is dropped, not answered: the peer will
      // retry or re-handshake, and the relay is blind either way.
      return
    }
    const rpc = this.rpc.get(from)
    if (rpc) rpc.onMessage(opened)
  }

  up(from) {
    if (this.links.get(from) === 'up') return
    this.links.set(from, 'up')
    this.linkedAt.set(from, this.now())
    this.linking.delete(from)
    this.answer(from)
    this.events({ type: 'up', id: from })
  }

  /** One relay frame as it is: `[destination][payload]`. */
  send(to, payload) {
    if (!this.socket || this.socket.readyState !== 1) {
      throw new Error('the relay socket is not open')
    }
    const out = new Uint8Array(16 + payload.length)
    out.set(idBytes(to), 0)
    out.set(payload, 16)
    this.socket.send(out)
  }

  /** One relay frame with its payload sealed by the link. */
  sendSealed(to, plaintext) {
    this.send(to, this.wasm.seal(this.handleFor(to), plaintext))
  }

  /** Registers the account's other devices' public keys, as the registry
   *  answered them. */
  knowDevices(devices) {
    for (const device of devices) {
      if (device.id === this.deviceId || !device.noise_pubkey) continue
      const next = base64urlToBytes(device.noise_pubkey)
      const prev = this.peers.get(device.id)
      const changed = !prev || prev.length !== next.length || prev.some((byte, idx) => byte !== next[idx])
      this.peers.set(device.id, next)
      if (changed) {
        this.links.delete(device.id)
        this.linking.delete(device.id)
      }
    }
  }

  /** Starts a link a peer's frame showed is needed, if none is under way. */
  relink(peer) {
    if (!this.peers.has(peer) || this.linking.has(peer) || this.waiting.has(peer)) return
    this.linkTo(peer).catch(() => {})
  }

  /** Starts a link to `peer`: this side initiates when its id is the lower,
   *  or when `start` says the nudge went unanswered. */
  invite(peer, start = this.before(peer)) {
    if (this.links.get(peer) === 'up' || this.linking.has(peer)) return
    const key = this.peers.get(peer)
    if (!key) throw new Error('that device has no key on this account yet')
    this.linking.add(peer)
    if (start) {
      try {
        this.send(peer, this.wasm.initiate(this.handleFor(peer), key, this.accountId, idBytes(this.deviceId), idBytes(peer)))
      } catch (error) {
        this.linking.delete(peer)
        throw error
      }
    } else {
      // The higher id nudges the lower one to initiate, so two devices never
      // start a handshake at the same moment. A nudge is not sealed: there is
      // no link to seal it with.
      this.send(peer, new Uint8Array([NUDGE]))
    }
  }

  /** The device with the lower id initiates; ids are compared as bytes. */
  before(peer) {
    const mine = idBytes(this.deviceId)
    const theirs = idBytes(peer)
    for (let at = 0; at < 16; at += 1) {
      if (mine[at] !== theirs[at]) return mine[at] < theirs[at]
    }
    return false
  }

  /** Resolves once the link to `peer` is up, starting one if there is none. */
  async linkTo(peer, timeoutMs = LINK_TIMEOUT_MS) {
    if (this.revoked) throw new Error('this device was removed from the account')
    if (!this.socket || this.socket.readyState !== 1) {
      if (this.explicitClose) throw new Error('the relay socket is not open')
      await this.connect()
    }
    if (this.links.get(peer) === 'up') return
    const pending = this.waiting.get(peer)
    if (pending) return pending.promise
    let resolve, reject
    const promise = new Promise((yes, no) => {
      resolve = yes
      reject = no
    })
    const timer = setTimeout(() => this.refuse(peer, new Error('that device did not answer')), timeoutMs)
    // A frame can be lost, and a computer on an older RMA ignores a nudge while
    // it believes in a link this side lost. It answers a handshake whoever
    // starts it.
    const retry = setInterval(() => {
      this.linking.delete(peer)
      try {
        this.invite(peer, true)
      } catch (error) {
        this.refuse(peer, error)
      }
    }, this.attemptMs)
    this.waiting.set(peer, { resolve, reject, timer, retry, promise })
    try {
      this.invite(peer)
    } catch (error) {
      this.refuse(peer, error)
    }
    return promise
  }

  answer(peer) {
    const pending = this.waiting.get(peer)
    if (!pending) return
    clearTimeout(pending.timer)
    clearInterval(pending.retry)
    this.waiting.delete(peer)
    pending.resolve()
  }

  refuse(peer, error) {
    const pending = this.waiting.get(peer)
    this.linking.delete(peer)
    if (!pending) return
    clearTimeout(pending.timer)
    clearInterval(pending.retry)
    this.waiting.delete(peer)
    pending.reject(error)
  }

  /** The request layer to `peer`, once the link is up. */
  rpcTo(peer) {
    const existing = this.rpc.get(peer)
    if (existing) return existing
    const rpc = new Rpc({ send: (bytes) => this.sendSealed(peer, bytes) })
    this.rpc.set(peer, rpc)
    return rpc
  }

  /**
   * One call over the link: `call(peer, method, path, body)` answers
   * `{status, contentType, body}`. Opens the link first when it is not up,
   * because a request sealed before the handshake has nowhere to go.
   */
  async call(peer, method, path, body = null, options = {}) {
    await unlessAborted(this.linkTo(peer), options.signal)
    return this.rpcTo(peer).call(method, path, body, options)
  }

  fetchTo(peer) {
    return async (url, init = {}) => {
      const parsed = new URL(url, 'http://daemon')
      const method = (init.method ?? 'GET').toUpperCase()
      const headers = init.headers
      const contentType =
        headers && typeof headers.get === 'function'
          ? headers.get('content-type')
          : headers && typeof headers === 'object'
            ? headers['Content-Type'] ?? headers['content-type'] ?? null
            : null
      const answer = await this.call(peer, method, `${parsed.pathname}${parsed.search}`, init.body ?? null, {
        signal: init.signal ?? null,
        contentType,
      })
      return shaped(answer)
    }
  }

  close() {
    this.explicitClose = true
    this.socket?.close()
    this.socket = null
  }
}

/// Waits for the link only as long as the caller still wants the answer. The
/// link itself goes on for whoever asks next.
function unlessAborted(link, signal) {
  if (!signal) return link
  return new Promise((resolve, reject) => {
    const stop = () => reject(signal.reason)
    if (signal.aborted) stop()
    signal.addEventListener('abort', stop, { once: true })
    link.then(resolve, reject).finally(() => signal.removeEventListener('abort', stop))
  })
}

function safeJson(text) {
  try {
    return JSON.parse(text)
  } catch {
    return null
  }
}

/** A device id as the 16 bytes the prologue takes. */
export function idBytes(id) {
  const clean = String(id).replace(/-/g, '')
  const out = new Uint8Array(16)
  for (let at = 0; at < 16; at += 1) out[at] = parseInt(clean.slice(at * 2, at * 2 + 2), 16)
  return out
}

/** The same 16 bytes as the text form the registry and every map here use. */
export function uuidOf(bytes) {
  const text = hex(bytes)
  return `${text.slice(0, 8)}-${text.slice(8, 12)}-${text.slice(12, 16)}-${text.slice(16, 20)}-${text.slice(20)}`
}

export function hex(bytes) {
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('')
}

function base64urlToBytes(value) {
  const padded = value.replace(/-/g, '+').replace(/_/g, '/')
  const binary = atob(padded + '='.repeat((4 - (padded.length % 4)) % 4))
  return Uint8Array.from(binary, (char) => char.charCodeAt(0))
}
