// The console's answers to a plugin frame's calls, kept free of React so the
// rules are tested directly. plugins-host.jsx holds the frames and hands
// each call here; this module decides whether it is answered and with what.
//
// Three rules hold for every answer:
// - the frame gets only the call's own result: the console makes the
//   daemon request itself (the token rides there and nowhere else), and
//   hands back what the route answered, never the request it made;
// - a call is answered only when the plugin's install record allows it
//   (refusal() in plugin-runtime.js), and the chat calls go to the daemon,
//   which checks the record again and keeps a project's plugin inside its
//   project;
// - a plugin writes in a composer only after the user clicked its button
//   in that composer: a click is the grant, and nothing else makes one.

import { MAX_IMAGE_BYTES } from './composer-attachments.js'
import { HAPTICS } from './haptics.js'
import {
  CHAT_CALLS,
  fromBase64,
  insidePath,
  refusal,
  toBase64,
  viewKey,
  voiceRefusal,
  withDefaults,
} from './plugin-runtime.js'

export const MAX_INSERT = 100_000
// The composer's own limit, which the daemon holds every picture to.
export const MAX_ATTACH_BYTES = MAX_IMAGE_BYTES
// The daemon's own limit for a recording.
export const MAX_AUDIO_BYTES = 25 * 1024 * 1024
export const INPUT_STATES = new Set(['idle', 'active', 'busy'])

// A grant ends five minutes after the click that made it, at the latest.
export const GRANT_MS = 5 * 60 * 1000

// Which composers each plugin may write in. `composers` maps a composer's
// handle to { insert, attachKey }; `grants` maps a plugin to the handles the
// user clicked its button in, each with the button and when; `lastClick` is
// the handle of the plugin's last click. `now` is the clock (tests set it).
//
// A grant is short-lived: it ends when the plugin sets that button back to
// idle (its work is done), when the composer goes away or changes chats,
// or GRANT_MS after the click - whichever comes first.
export function composerGrants(now = () => Date.now()) {
  return { composers: new Map(), grants: new Map(), lastClick: new Map(), now }
}

// The user clicked a plugin's button `inputId` in the composer `handle`:
// the one way a grant is made.
export function grantClick(state, pluginId, handle, inputId = null) {
  const granted = state.grants.get(pluginId) ?? new Map()
  granted.set(handle, { input: inputId, at: state.now() })
  state.grants.set(pluginId, granted)
  state.lastClick.set(pluginId, handle)
}

// The grants a plugin holds now, the expired ones gone.
function liveGrants(state, pluginId) {
  const granted = state.grants.get(pluginId)
  if (!granted) return null
  for (const [handle, grant] of [...granted]) {
    if (state.now() - grant.at >= GRANT_MS) granted.delete(handle)
  }
  return granted
}

// Whether a plugin holds a live grant for the composer `handle`.
export function holdsGrant(state, pluginId, handle) {
  return Boolean(handle && liveGrants(state, pluginId)?.has(handle))
}

// The plugin set button `inputId` back to idle: the grants its clicks made
// end (in the composer it names, or in every composer).
export function endInputGrants(state, pluginId, inputId, handle = null) {
  const granted = state.grants.get(pluginId)
  if (!granted) return
  for (const [h, grant] of [...granted]) {
    if (grant.input === inputId && (handle == null || h === handle)) granted.delete(h)
  }
}

// A composer went away, or now belongs to another chat: no plugin may write
// in it any more.
export function forgetComposer(state, handle) {
  for (const granted of state.grants.values()) granted.delete(handle)
  for (const [id, last] of [...state.lastClick]) if (last === handle) state.lastClick.delete(id)
}

// A plugin turned off or removed loses its grants.
export function dropGrants(state, livePluginIds) {
  for (const id of [...state.grants.keys()]) if (!livePluginIds.has(id)) state.grants.delete(id)
  for (const id of [...state.lastClick.keys()]) if (!livePluginIds.has(id)) state.lastClick.delete(id)
}

// The composer a plugin writes in: the one it names (a handle a click gave
// it), else the one whose button the user clicked last - only while that
// click's grant lives, and only while that very composer is open.
export function composerFor(state, pluginId, handle) {
  const chosen = handle ?? state.lastClick.get(pluginId) ?? null
  if (!holdsGrant(state, pluginId, chosen)) {
    throw new Error('A plugin writes in a composer only after the user clicks its button there.')
  }
  const target = state.composers.get(chosen)
  if (target) return target
  throw new Error('That composer has closed.')
}

// Whether the user is with this plugin: its view is the one they are in, or
// they clicked its composer button and its work is not done. A sheet takes the
// screen and a tap is felt in the hand, so neither comes out of nowhere.
function attended(deps, { plugin }, frame, here) {
  return here(frame) || Boolean(liveGrants(deps.grants, plugin.id)?.size)
}

export const MAX_SHEET_ITEMS = 40
const HAPTIC_GAP_MS = 50

const words = (value, limit) => (typeof value === 'string' ? value.trim().slice(0, limit) : '')

// A plugin's sheet as the console draws it: plain rows, each with an id of
// the plugin's own to answer with.
export function sheetOf({ title, items } = {}) {
  if (!Array.isArray(items) || !items.length) throw new Error('A sheet needs a list of items.')
  if (items.length > MAX_SHEET_ITEMS) throw new Error(`A sheet holds up to ${MAX_SHEET_ITEMS} items.`)
  const seen = new Set()
  const rows = items.map((item) => {
    const id = typeof item?.id === 'string' ? item.id : ''
    const label = words(item?.label, 80)
    if (!id || !label) throw new Error('Every item in a sheet needs an id and a label.')
    if (seen.has(id)) throw new Error(`Two items in the sheet are named ${id}.`)
    seen.add(id)
    return {
      id,
      label,
      hint: words(item.hint, 80) || null,
      icon: words(item.icon, 40) || null,
      checked: typeof item.checked === 'boolean' ? item.checked : null,
      danger: item.danger === true,
      disabled: item.disabled === true,
    }
  })
  return { title: words(title, 60) || null, items: rows }
}

// The settings answer, whichever shape the daemon gives it.
export const settingsView = (reply) => {
  const view = reply?.result ?? reply ?? {}
  return { values: view.values ?? {}, secrets: view.secrets ?? {} }
}

// The calls a frame may make. Each takes the plugin's record (`{ plugin,
// ui, name }`) and the call's params, and answers [result, transfer?].
// `deps` is what the console lends: its api, a note in the app, opening a
// view, Settings or Models, a composer button's state, an attachment, and the
// composer grants.
export function makeCalls(deps) {
  const chat = (method) => async ({ plugin }, params) => {
    const answer = await deps.api().pluginCall(plugin.id, CHAT_CALLS[method], chatParams(method, params))
    return [answer?.result ?? null]
  }
  const wholeBuffer = (encoded) => {
    const bytes = fromBase64(encoded ?? '')
    return bytes.byteOffset === 0 && bytes.byteLength === bytes.buffer.byteLength ? bytes.buffer : bytes.slice().buffer
  }
  const mayUse = (kind, { plugin, name }) => {
    const refused = voiceRefusal(kind, { name, powers: plugin.powers ?? [] })
    if (refused) throw new Error(refused)
  }
  const felt = new Map()
  return {
    // Felt only in RMA on a phone; anywhere else it is nothing, not an error.
    haptic: async (record, { kind }, frame) => {
      if (!HAPTICS.includes(kind)) throw new Error(`Name ${HAPTICS.slice(0, -1).join(', ')} or ${HAPTICS.at(-1)}.`)
      const now = deps.grants.now()
      if (now - (felt.get(record.plugin.id) ?? -Infinity) < HAPTIC_GAP_MS || !attended(deps, record, frame, deps.shown)) return [null]
      felt.set(record.plugin.id, now)
      deps.haptic(kind)
      return [null]
    },

    // The id of the row the user chose, or null when they closed it.
    sheet: async (record, params, frame) => {
      const asked = sheetOf(params)
      if (!attended(deps, record, frame, deps.focused)) {
        throw new Error('A plugin opens a sheet only in the view the user is in, or after they click its composer button.')
      }
      return [await deps.openSheet({ ...asked, record, frame, at: params.at })]
    },

    'settings.get': async ({ plugin, ui }) => [
      withDefaults(settingsView(await deps.api().pluginSettings(plugin.id)), ui.settings),
    ],

    'files.read': async ({ plugin }, { path }) => {
      if (!insidePath(path)) throw new Error(`${path} is not a path inside the plugin's folder`)
      const file = await deps.api().pluginFile(plugin.id, path)
      return [{ type: file.type, bytes: file.bytes }, [file.bytes]]
    },

    'ui.toast': async ({ name }, { text }) => {
      const words = String(text ?? '').trim()
      if (words) deps.toast(name, words.slice(0, 280))
      return [null]
    },

    'ui.openView': async ({ plugin, ui }, { view }) => {
      const target = view ? ui.views.find((v) => v.id === view) : ui.views[0]
      if (!target) throw new Error(view ? `There is no view named ${view}.` : 'This plugin has no view.')
      deps.openView(viewKey(plugin.id, target.id))
      return [null]
    },

    'ui.openSettings': async ({ plugin, ui }) => {
      if (!ui.settings.length) throw new Error('This plugin has no settings.')
      deps.openSettings(plugin.id)
      return [null]
    },

    'ui.connectModels': async (record, { kind }) => {
      mayUse(kind, record)
      await deps.connectModels(kind)
      return [null]
    },

    'models.chosen': async (record, { kind }) => {
      mayUse(kind, record)
      const reply = await deps.api().pluginVoiceModel(record.plugin.id, kind)
      return [{ model: reply?.model ?? null }]
    },

    'models.transcribe': async ({ plugin }, { audio, mime, language, prompt }) => {
      if (!(audio instanceof ArrayBuffer) || !audio.byteLength) throw new Error('There is no audio to write down.')
      if (audio.byteLength > MAX_AUDIO_BYTES) throw new Error('The recording is over 25 MB. Try a shorter one.')
      const reply = await deps.api().pluginTranscribe(plugin.id, {
        audio: toBase64(audio),
        mime: String(mime ?? ''),
        ...(language ? { language: String(language) } : {}),
        ...(prompt ? { prompt: String(prompt) } : {}),
      })
      return [{ text: String(reply?.text ?? ''), model: reply?.model ?? null }]
    },

    'models.speak': async ({ plugin }, { text, voice }) => {
      const reply = await deps.api().pluginSpeak(plugin.id, {
        text: String(text ?? ''),
        ...(voice ? { voice: String(voice) } : {}),
      })
      const audio = wholeBuffer(reply?.audio)
      return [{ audio, mime: reply?.mime ?? 'audio/mpeg', model: reply?.model ?? null }, [audio]]
    },

    'composer.setState': async ({ plugin, ui }, { input, state, label, title, composer }) => {
      if (!ui.inputs.some((i) => i.id === input)) throw new Error(`There is no composer button named ${input}.`)
      const scoped = holdsGrant(deps.grants, plugin.id, composer)
      const next = INPUT_STATES.has(state) ? state : 'idle'
      // Back at rest, the button's work is done: its grants end.
      if (next === 'idle') endInputGrants(deps.grants, plugin.id, input, composer ?? null)
      deps.setInputState(`${plugin.id}/${input}`, {
        state: next,
        label: typeof label === 'string' && label.trim() ? label.trim().slice(0, 40) : null,
        title: typeof title === 'string' && title.trim() ? title.trim().slice(0, 120) : null,
        // One composer's button only, when the plugin names one it was
        // handed by a click; every composer's otherwise.
        composer: scoped ? composer : null,
      })
      return [null]
    },

    'composer.insert': async ({ plugin }, { text, composer }) => {
      const target = composerFor(deps.grants, plugin.id, composer)
      target.insert(String(text ?? '').slice(0, MAX_INSERT))
      return [null]
    },

    'composer.attach': async ({ plugin }, { name, mime, bytes, composer }) => {
      const target = composerFor(deps.grants, plugin.id, composer)
      if (!/^image\/(png|jpeg|gif|webp)$/i.test(mime ?? '')) {
        throw new Error('Only pictures (PNG, JPEG, GIF, WebP) can be attached for now.')
      }
      if (!(bytes instanceof ArrayBuffer) || bytes.byteLength > MAX_ATTACH_BYTES) {
        throw new Error('A picture can be up to 5 MB.')
      }
      deps.attach(
        { kind: 'image', name: String(name ?? 'picture').slice(0, 120), mime, dataUrl: `data:${mime};base64,${toBase64(bytes)}` },
        target.attachKey,
      )
      return [null]
    },

    // A process plugin's page asks its program (ui/request): what it answers
    // comes back as it is.
    'program.request': async ({ plugin }, { name, params }) => {
      const asked = String(name ?? '').trim()
      if (!asked || asked.length > 100) throw new Error('Name the request.')
      const reply = await deps.api().pluginRequest(plugin.id, asked, params && typeof params === 'object' ? params : {})
      return [reply?.result ?? null]
    },

    'chats.list': chat('chats.list'),
    'chats.read': chat('chats.read'),
    'chats.start': chat('chats.start'),
    'chats.steer': chat('chats.steer'),
    'chats.stop': chat('chats.stop'),

    fetch: async ({ plugin }, { url, method, headers, body, timeoutMs }) => {
      const reply = await deps.api().pluginFetch(plugin.id, {
        url: String(url ?? ''),
        method: String(method ?? 'GET'),
        headers: Array.isArray(headers)
          ? headers.filter((h) => Array.isArray(h) && h.length === 2).map(([n, v]) => [String(n), String(v)])
          : [],
        body: body instanceof ArrayBuffer && body.byteLength ? toBase64(body) : null,
        ...(Number.isFinite(timeoutMs) ? { timeout_ms: timeoutMs } : {}),
      })
      const answer = wholeBuffer(reply?.body)
      return [{ status: reply?.status ?? 502, headers: reply?.headers ?? [], body: answer }, [answer]]
    },
  }
}

// The frame's words for a chat call, in the daemon's shape: the chat by
// its id, and only the fields the method reads.
function chatParams(method, params = {}) {
  const id = params.id == null ? undefined : String(params.id)
  switch (method) {
    case 'chats.read':
    case 'chats.stop':
      return { chat: id }
    case 'chats.steer':
      return { chat: id, text: String(params.text ?? '') }
    case 'chats.start':
      return {
        harness: params.harness ?? undefined,
        workspace: params.workspace ?? undefined,
        model: params.model ?? undefined,
        prompt: typeof params.text === 'string' && params.text.trim() ? params.text : undefined,
      }
    default:
      return {}
  }
}

// One call answered: refused in plain words when the record does not allow
// it, else the call's own result. Answers { result, transfer } or { error }.
export async function answerCall(record, message, calls, frame = null) {
  if (!record || !record.plugin.enabled) return { error: 'This plugin is turned off.' }
  const method = String(message.method ?? '')
  const refused = refusal(method, {
    name: record.name,
    powers: record.plugin.powers ?? [],
    inputs: record.ui.inputs,
    runtime: record.plugin.runtime ?? 'js',
  })
  if (refused) return { error: refused }
  const handler = Object.hasOwn(calls, method) ? calls[method] : null
  if (!handler) return { error: `There is no openremote call named ${method}.` }
  try {
    const params = message.params && typeof message.params === 'object' ? message.params : {}
    const [result, transfer] = await handler(record, params, frame)
    return { result: result ?? null, transfer }
  } catch (err) {
    // `code` names a refusal a plugin can act on, such as no_model.
    return { error: String(err?.message ?? err), ...(typeof err?.code === 'string' ? { code: err.code } : {}) }
  }
}
