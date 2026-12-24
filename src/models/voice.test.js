import assert from 'node:assert/strict'
import test from 'node:test'
import { adoptVoice, moveWords, needsVoiceServer, voiceModelOf, voiceWindow } from './voice.js'

const KIND = 'speech_to_text'
const whisper = (over = {}) => ({
  id: 'w',
  enabled: true,
  models: [{ id: 'chatty', type: 'chat' }, { id: 'whisper-1', type: KIND }],
  ...over,
})

function fakeApi({ offers = [], defaults = {}, moves = null } = {}) {
  const set = []
  return {
    set,
    voiceMoves: moves ?? (async () => ({ offers })),
    modelDefaults: async () => defaults,
    setModelDefault: async (kind, choice) => { set.push([kind, choice]) },
  }
}

test('a voice model counts only on a connection that works', () => {
  assert.equal(voiceModelOf(whisper(), KIND).id, 'whisper-1')
  assert.equal(voiceModelOf(whisper(), 'text_to_speech'), null)
  assert.equal(voiceModelOf(whisper({ enabled: false }), KIND), null)
  assert.equal(voiceModelOf(whisper({ last_check: { ok: false } }), KIND), null)
  assert.equal(voiceModelOf(null, KIND), null)
})

test('the connect dialog opens at once only when there is nothing to choose or move', async () => {
  const ask = (connections, options, kind = KIND) => needsVoiceServer(fakeApi(options), kind, async () => connections)
  assert.equal(await ask([]), true)
  assert.equal(await ask([whisper()]), false)
  assert.equal(await ask([], { offers: [{ plugin: 'dictation' }] }), false)
  assert.equal(await ask([], { offers: [{ plugin: 'dictation' }] }, 'text_to_speech'), true)
  // An older RMA refuses the route, which is no offer.
  assert.equal(await ask([], { moves: async () => { throw new Error('HTTP 404') } }), true)
  assert.equal(await needsVoiceServer(fakeApi(), KIND, async () => { throw new Error('offline') }), false)
})

test('a server connected for a plugin is chosen only where nothing was', async () => {
  const empty = fakeApi()
  assert.equal(await adoptVoice(empty, KIND, whisper()), true)
  assert.deepEqual(empty.set, [[KIND, { connection_id: 'w', model: 'whisper-1' }]])
  const chosen = fakeApi({ defaults: { [KIND]: { connection_id: 'x', model: 'y' } } })
  assert.equal(await adoptVoice(chosen, KIND, whisper()), false)
  assert.equal(await adoptVoice(empty, 'text_to_speech', whisper()), false)
  assert.equal(chosen.set.length, 0)
})

test('the Apps window opens on Models only for a plugin that asked', async () => {
  const api = fakeApi()
  let reads = 0
  const deps = { api, refreshConnections: async () => { reads += 1 } }
  assert.deepEqual(voiceWindow(true, deps), {})
  assert.deepEqual(voiceWindow(false, deps), {})
  const props = voiceWindow({ kind: KIND, connect: true }, deps)
  assert.equal(props.initialTab, 'models')
  assert.equal(props.initialConnect, true)
  await props.onConnected(whisper())
  assert.equal(reads, 1)
})

test('the offer names the server, the model, and who could use the key', () => {
  const words = moveWords({ address: '127.0.0.1:8080', model: 'whisper-1', has_key: true }, 'Dictation')
  assert.equal(words.title, 'Move your Dictation server to Models')
  assert.match(words.detail, /127\.0\.0\.1:8080/)
  assert.match(words.detail, /and its key too/)
  assert.doesNotMatch(moveWords({ address: 'h', model: 'm' }, 'Dictation').detail, /key/)
})
