import assert from 'node:assert/strict'
import test from 'node:test'
import { addChoices, providerName, providerOn, providerRows, setProviderOn } from './app-providers.js'
import { REDACTED_SECRET } from './app-settings.js'

test('a provider is one row, whichever of its files it is in', () => {
  const settings = {
    provider: { lab: { name: 'Lab server', models: { a: {} } } },
    providers: { openrouter: { settings: { apiKey: REDACTED_SECRET } }, groq: { settings: {} } },
  }
  const view = { auth: {
    accounts: [{ id: '1', provider: 'openai', label: 'a', active: true }, { id: '2', provider: 'openai', label: 'b' }],
    api_keys: [{ name: 'openrouter', provider: 'openrouter' }],
  } }
  const rows = providerRows('opencode', { settings, modelsConfig: null, view })
  // Groq has had its key removed, so there is nothing left of it to show.
  assert.deepEqual(rows.map(({ id, name, detail }) => [id, name, detail]), [
    ['openai', 'OpenAI', '2 sign-ins'], ['openrouter', 'OpenRouter', 'Key saved'], ['lab', 'Lab server', '1 model'],
  ])
  assert.equal(rows[1].entry, null)
  assert.equal(rows[2].older, true)
})

test('turning a provider off and on leaves the file as it was', () => {
  const off = setProviderOn({ model: 'a' }, 'groq', false)
  assert.deepEqual(off, { model: 'a', disabled_providers: ['groq'] })
  assert.equal(providerOn(off, 'groq'), false)
  assert.deepEqual(setProviderOn(off, 'groq', true), { model: 'a' })
})

test('a file that names the only providers to use gets the one that is turned on', () => {
  const only = { enabled_providers: ['openai'] }
  assert.equal(providerOn(only, 'groq'), false)
  assert.deepEqual(setProviderOn(only, 'groq', true), { enabled_providers: ['openai', 'groq'] })
})

test('Add offers a sign-in or a search only where there is one, and every choice once', () => {
  for (const appId of ['opencode', 'pi', 'freehand']) {
    const ids = addChoices(appId, { signIn: true, find: true }).map(({ id }) => id)
    assert.equal(new Set(ids).size, ids.length, appId)
    const bare = addChoices(appId, { signIn: false, find: false }).map(({ id }) => id)
    assert.ok(!bare.includes('sign-in') && !bare.includes('find'), appId)
  }
  assert.equal(providerName('OPENAI_API_KEY'), 'OpenAI')
  assert.equal(providerName('cerebras'), 'cerebras')
})
