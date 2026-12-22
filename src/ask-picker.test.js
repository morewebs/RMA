import assert from 'node:assert/strict'
import test from 'node:test'
import { chipLabel, createModelLists, joinModel, keptModel, pickModel, splitModel } from './ask-picker.js'

test('a chat model names its provider, split at the first colon only', () => {
  assert.deepEqual(splitModel('ollama:qwen2.5-coder:14b'), { provider: 'ollama', model: 'qwen2.5-coder:14b' })
  assert.deepEqual(splitModel('openai:'), { provider: 'openai', model: '' })
  assert.deepEqual(splitModel('claude-opus-5'), { provider: '', model: 'claude-opus-5' })
  assert.equal(joinModel('ollama', 'qwen2.5-coder:14b'), 'ollama:qwen2.5-coder:14b')
})

test('the model kept is the saved one, else the preferred, else the default, else the first', () => {
  const google = { prefer: 'flash', defaultModel: 'gemini-2.0-flash' }
  assert.equal(pickModel(google, ['a', 'b'], 'b'), 'b')
  assert.equal(pickModel(google, ['gemini-pro', 'gemini-3-flash'], 'gone'), 'gemini-3-flash')
  assert.equal(pickModel({ prefer: null, defaultModel: 'auto' }, ['x', 'auto'], 'gone'), 'auto')
  assert.equal(pickModel({ prefer: null, defaultModel: 'auto' }, ['x', 'y'], ''), 'x')
  assert.equal(pickModel(google, [], 'b'), null)
  // A plan's own tool chooses its model, except Claude Code.
  assert.equal(keptModel({ id: 'openai', prefer: 'mini', defaultModel: 'gpt-4o' }, [''], 'gpt-4o', { plan: true }), null)
  assert.equal(keptModel({ id: 'anthropic', prefer: 'opus', defaultModel: 'claude-opus-5' }, ['claude-opus-5'], '', { plan: true }), 'claude-opus-5')
})

test('the model button names the tool when a plan answers', () => {
  assert.equal(chipLabel({ provider: 'openai', model: 'gpt-4o' }), 'gpt-4o')
  assert.equal(chipLabel({ provider: 'anthropic', model: 'claude-opus-5', tool: 'Claude Code' }), 'claude-opus-5 · Claude Code')
  assert.equal(chipLabel({ provider: 'openai', model: 'gpt-4o', tool: 'Codex CLI' }), 'Codex CLI')
  assert.equal(chipLabel({ provider: 'ollama', model: '' }), 'Choose a model')
})

function lists() {
  const asked = []
  const pending = []
  const source = createModelLists((provider) => new Promise((resolve, reject) => {
    asked.push(provider)
    pending.push({ resolve, reject })
  }))
  return { source, asked, pending }
}

test('a cloud list is asked once per provider and plan, a server every time', async () => {
  const { source, asked, pending } = lists()
  const first = source.load({ id: 'openai' })
  pending[0].resolve(['a'])
  assert.deepEqual(await first, { models: ['a'] })
  assert.deepEqual(await source.load({ id: 'openai' }), { models: ['a'] })
  const planned = source.load({ id: 'openai', plan: true })
  pending[1].resolve([''])
  await planned
  for (const i of [2, 3]) {
    const server = source.load({ id: 'ollama', server: true })
    pending[i].resolve(['m'])
    await server
  }
  assert.deepEqual(asked, ['openai', 'openai', 'ollama', 'ollama'])
})

test('an answer that arrives after another provider was picked is ignored', async () => {
  const { source, pending } = lists()
  const slow = source.load({ id: 'google' })
  const fast = source.load({ id: 'openai' })
  pending[1].resolve(['b'])
  pending[0].reject(new Error('late'))
  assert.equal(await slow, null)
  assert.deepEqual(await fast, { models: ['b'] })
  const closed = source.load({ id: 'openrouter' })
  source.close()
  pending[2].resolve(['c'])
  assert.equal(await closed, null)
})

test('a failed list hands back the error and is asked again next time', async () => {
  const { source, asked, pending } = lists()
  const failed = source.load({ id: 'openai' })
  const error = new Error('no')
  pending[0].reject(error)
  assert.deepEqual(await failed, { error })
  source.load({ id: 'openai' })
  assert.equal(asked.length, 2)
})
