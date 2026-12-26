import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { answerRequest, chatOrigin, openRequest, openingChoices } from './new-chat-opening.js'
import { readChoices } from './draft-choices.js'

const draftOf = (over = {}) => ({
  ...readChoices('{}'), projectId: 'website', harness: 'codex', model: 'gpt', source: 'app', effort: 'high',
  permission: 'bypass_permissions', fast: true, ...over,
})
// What resolveStart answers (new-chat-start.js).
const START = {
  harness: 'grok', model: 'grok-4', source: null, effort: null, permission: 'plan', fast: false, projectId: 'atlas', gone: null,
}
const HERE = { target: null, projectId: 'rma', workspace: null }

test('a draft comes back with all it was set to, over what new chats start with', () => {
  const open = openingChoices({ draft: draftOf(), origin: HERE, start: START })
  assert.equal(open.projectId, 'website')
  assert.equal(open.harness, 'codex')
  assert.equal(open.model, 'gpt')
  assert.equal(open.source, 'app')
  assert.equal(open.effort, 'high')
  assert.equal(open.permission, 'bypass_permissions')
  assert.equal(open.fast, true)
  assert.equal(open.heldFor, 'codex')
  assert.equal(open.pending, null, 'no setup may settle over it')
  assert.equal(openingChoices({ draft: draftOf({ projectId: null }), origin: HERE }).projectId, null, 'No project is a choice too')
})

test('a fresh page starts in the project of the chat it was opened from', () => {
  const open = openingChoices({ origin: HERE, start: START })
  assert.equal(open.projectId, 'rma')
  assert.equal(open.pending.projectId, null, 'a starred setup does not move it')
  assert.equal(open.pending.model, 'grok-4')
})

test('otherwise it opens on what new chats start with, from the first frame', () => {
  const open = openingChoices({ start: START })
  assert.deepEqual([open.harness, open.model, open.permission, open.heldFor], ['grok', 'grok-4', 'plan', 'grok'])
  assert.equal(open.pending.starts, true, 'the lists of its App still check it')
  assert.equal(open.pending.projectId, 'atlas')
  assert.equal(open.projectId, null)
  const none = { ...START, harness: null, model: null, permission: null, projectId: null }
  assert.equal(openingChoices({ start: none }).pending, null)
  assert.equal(openingChoices({ start: { ...none, gone: { what: 'setup' } } }).pending.gone.what, 'setup')
  assert.equal(openingChoices().harness, null)
})

test('the + of a project moves a draft there and leaves the rest as it was', () => {
  const open = openingChoices({ shortcut: { id: 'atlas', target: null, nonce: 1 }, draft: draftOf(), origin: HERE })
  assert.equal(open.projectId, 'atlas')
  assert.equal(open.harness, 'codex')
  assert.equal(open.permission, 'bypass_permissions')
})

test('a setup that names an App takes none of the draft\'s words for another', () => {
  const seed = { nonce: 1, harness: 'pi', model: 'pi-1' }
  const open = openingChoices({ seed, draft: draftOf(), start: START })
  assert.equal(open.harness, 'pi')
  assert.equal(open.pending, seed)
  assert.equal(open.permission, null)
  assert.equal(open.heldFor, null)
  assert.equal(open.projectId, 'website', 'it named no project, so the draft keeps its own')
  const bot = openingChoices({ seed: { nonce: 2, botId: 'scout' }, draft: draftOf() })
  assert.equal(bot.harness, 'codex')
  assert.equal(bot.pending, null)
})

test('a project never opens on a computer that does not have it', () => {
  const away = draftOf({ target: 'server' })
  const cloud = openingChoices({ cloud: true, draft: away })
  assert.equal(cloud.target, 'server')
  assert.equal(cloud.projectId, 'website')
  const local = openingChoices({ draft: away })
  assert.equal(local.target, null)
  assert.equal(local.projectId, null)
  assert.equal(local.harness, 'codex')
  assert.deepEqual(local.dropped, ['machine', 'project'])
  const moved = openingChoices({ cloud: true, seed: { nonce: 1, harness: 'pi', target: 'laptop' }, draft: away })
  assert.equal(moved.target, 'laptop')
  assert.equal(moved.projectId, null)
})

test('a browser starts on its machine unless the chat or the draft names another', () => {
  assert.equal(openingChoices({ cloud: true, home: 'server' }).target, 'server')
  assert.equal(openingChoices({ cloud: true, home: 'server', draft: draftOf({ target: 'laptop' }) }).target, 'laptop')
  const open = openingChoices({ cloud: true, home: 'server', origin: { target: 'laptop', projectId: null, workspace: '/a' } })
  assert.equal(open.target, 'laptop')
  assert.deepEqual(open.workspace, { workspace: '/a', target: 'laptop' })
})

test('a request made once does not repeat over a draft', () => {
  const seed = { nonce: 'seed-1' }
  assert.equal(openRequest(seed, { drafted: true }), seed)
  answerRequest(seed)
  assert.equal(openRequest(seed, { drafted: true }), null)
  assert.equal(openRequest(seed, { drafted: false }), seed, 'an untouched page opens on it again')
  assert.equal(openRequest(seed, { once: true }), null)
  assert.equal(openRequest(null), null)
})

test('the chat on screen says its project, as the sidebar groups it', () => {
  const projects = [{ id: 'rma', folders: ['/rma'] }, { id: 'website', folders: ['/website'] }]
  const sessions = [
    { id: 'a', workspace: '/rma' },
    { id: 'w', parent: 'a', workspace: '/worktrees/w' },
    { id: 'loose', workspace: '/elsewhere' },
    { id: 'home' },
    { id: 'away', workspace: '/website', executor: 'server' },
  ]
  const from = (composer, over = {}) => chatOrigin({ composer, sessions, chats: {}, projects, thisDevice: 'me', ...over })
  assert.deepEqual(from('a'), { target: null, projectId: 'rma', workspace: null })
  assert.equal(from('a::pane').projectId, 'rma', 'from a split pane too')
  assert.equal(from('w').projectId, 'rma', 'a worker counts for its lead')
  for (const none of ['loose', 'home', 'new', null, 'gone']) assert.equal(from(none), null, String(none))
  assert.equal(from('away'), null, 'Local has no project of another computer')
  assert.deepEqual(from('away', { cloud: true }), { target: 'server', projectId: null, workspace: '/website' })
  assert.equal(from('away', { cloud: true, home: 'server' }).projectId, 'website')
  assert.equal(from('new-one', { chats: { 'new-one': { id: 'new-one', workspace: '/website' } } }).projectId, 'website')
})

test('New chat opens by these rules and keeps the choices beside the text', () => {
  const view = readFileSync(new URL('./NewChat.jsx', import.meta.url), 'utf8')
  for (const [state, field] of [
    ['draftTarget, setTarget', 'target'], ['projectId, setProjectId', 'projectId'], ['harness, setHarness', 'harness'],
    ['model, setModel', 'model'], ['effort, setEffort', 'effort'], ['permission, setPermission', 'permission'],
    ['fast, setFast', 'fast'], ['askedAccount, setAskedAccount', 'account'], ['accountSelection, setAccountSelection', 'accountPick'],
  ]) assert.ok(view.includes(`const [${state}] = useState(opening.${field})`), field)
  assert.match(view, /draftChoices\.write\(composerKey, text === '' && !attached\.length \? null : \{/)
  assert.match(view, /clearSentDraft\(\)\r?\n\s*composerDrafts\.move\(composerKey, [^\n]*\r?\n\s*draftChoices\.sent\(composerKey\)/, 'the text goes first')
})
