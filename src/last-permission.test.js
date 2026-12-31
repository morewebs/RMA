import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync, readdirSync } from 'node:fs'

const store = new Map()
globalThis.localStorage = { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, String(v)) }

const {
  BOT_PERMISSIONS, carryPermission, loadPermission, migratePermission, movedPermission, permissionAfter, readStored, rememberPermission, startingPermission,
} = await import('./last-permission.js')
const { PERMISSION_MODES } = await import('./bots.js')

const app = (id, words, standard = 'manual') => ({
  id, default_permission: standard, permission_modes: words.map((w) => ({ w, l: w })),
})
const CLAUDE = app('claude', ['manual', 'accept_edits', 'plan', 'auto', 'bypass_permissions'])
const CODEX = app('codex', ['manual', 'accept_edits', 'bypass_permissions'])
const pick = (from, word, memory) => permissionAfter(memory, { app: from.id, word, modes: from.permission_modes })

test('Plan carries its policy only where supported, never as unrestricted Bypass', () => {
  const app = { ...CLAUDE, permission_modes: CLAUDE.permission_modes.map(row => ({ ...row, plan_toggle: row.w === 'plan' })) }
  const memory = pick(app, 'plan+bypass_permissions')
  assert.equal(carryPermission(memory, app), 'plan+bypass_permissions')
  assert.equal(carryPermission(memory, CLAUDE), 'plan')
  assert.equal(carryPermission(memory, CODEX), 'manual')
})

test('the last permission picked is where the next one starts, full access included', () => {
  assert.equal(carryPermission(null, CLAUDE), null, 'nothing picked yet: the App\'s own default')
  for (const word of ['manual', 'plan', 'auto', 'bypass_permissions']) assert.equal(carryPermission(pick(CLAUDE, word), CLAUDE), word)
  const changed = pick(CODEX, 'manual', pick(CLAUDE, 'bypass_permissions'))
  assert.equal(carryPermission(changed, CLAUDE), 'manual', 'one value for every App')
})

test('another App gets its mode with the same meaning, in its own word', () => {
  const old = app('old', ['default', 'acceptEdits', 'bypassPermissions'], 'default')
  assert.equal(carryPermission(pick(CLAUDE, 'accept_edits'), old), 'acceptEdits')
  assert.equal(carryPermission(pick(old, 'bypassPermissions'), CODEX), 'bypass_permissions')
})

test('without one it is the last picked for that App, then its default', () => {
  const auto = pick(CLAUDE, 'auto', pick(CODEX, 'accept_edits'))
  assert.equal(carryPermission(auto, CODEX), 'accept_edits')
  assert.equal(carryPermission(pick(CLAUDE, 'auto'), CODEX), 'manual')
})

test('it never allows more than what was picked', () => {
  const before = pick(CODEX, 'bypass_permissions')
  assert.equal(carryPermission(pick(CLAUDE, 'auto', before), CODEX), 'manual', 'not the Bypass picked there before')
  const open = app('open', ['manual', 'accept_edits', 'bypass_permissions'], 'bypass_permissions')
  assert.equal(carryPermission(pick(CLAUDE, 'auto'), open), 'accept_edits', 'nor a default that allows more')
  assert.equal(carryPermission(pick(CLAUDE, 'plan'), open), 'manual', 'the strictest it has')
})

test('going to another App takes the permission on screen, not the remembered one', () => {
  const memory = pick(CLAUDE, 'bypass_permissions')
  assert.equal(movedPermission('plan', CLAUDE, app('next', ['manual', 'plan']), memory), 'plan')
  assert.equal(movedPermission('auto', CLAUDE, CODEX, memory), 'manual')
  assert.equal(movedPermission(null, CLAUDE, CODEX, memory), 'bypass_permissions')
})

test('new chats and new rules start from it, a saved rule keeps its own', () => {
  const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')
  assert.match(read('./NewChat.jsx'), /const pickPermission = \(id\) => \{[^}]*rememberPermission\(/)
  const form = read('./AutomationForm.jsx')
  assert.match(form, /useState\(rule\?\.permission_mode \?\? starts\?\.permission \?\? null\)/)
  assert.match(form, /editing \? null : newChatStart\(\)/)
  assert.doesNotMatch(form, /items=\{\[\{ id: '', name: 'App default' \}, \.\.\.permissionItems\]\}/)
  assert.match(read('./PermissionIcon.jsx'), /shared === 'bypass_permissions' \? ' is-full'/)
})

test('a mode with no shared meaning stays with its App', () => {
  const codexOld = app('codex', ['untrusted', 'on-request', 'never'], 'untrusted')
  const never = pick(codexOld, 'never')
  assert.equal(carryPermission(never, codexOld), 'never')
  assert.equal(carryPermission(never, CLAUDE), 'manual', 'it refuses, so it is not Bypass')
  const own = { id: 'opencode', permission_modes: [{ w: 'build', l: 'Build', native: true }, { w: 'plan', l: 'Plan', native: true }] }
  assert.equal(carryPermission(pick(own, 'build'), own), 'build')
  assert.equal(carryPermission(pick(own, 'build'), CLAUDE), 'manual')
  assert.equal(carryPermission(pick(CLAUDE, 'plan'), own), 'plan')
})

test('an App that offers none, or a word it does not offer, changes nothing', () => {
  const memory = pick(CLAUDE, 'plan')
  assert.equal(carryPermission(memory, { id: 'pi', permission_modes: [] }), null)
  assert.deepEqual(permissionAfter(memory, { app: 'codex', word: 'auto', modes: CODEX.permission_modes }), memory)
  assert.deepEqual(permissionAfter(memory, { app: 'codex', word: null, modes: CODEX.permission_modes }), memory)
})

test('a bot starts from the same value, in its own words, and gives it back', () => {
  assert.deepEqual(BOT_PERMISSIONS.permission_modes.map(({ w }) => w).sort(), PERMISSION_MODES.map(({ id }) => id).sort())
  assert.equal(carryPermission(pick(CLAUDE, 'bypass_permissions'), BOT_PERMISSIONS), 'full_access')
  assert.equal(carryPermission(pick(CLAUDE, 'auto'), BOT_PERMISSIONS), 'ask_for_approval')
  assert.equal(carryPermission(pick(BOT_PERMISSIONS, 'workspace_write'), CLAUDE), 'accept_edits')
})

test('an earlier default permission stays with its App until one is picked', () => {
  const old = { harness: 'codex', permissions: { codex: 'bypass_permissions' } }
  const memory = migratePermission(old)
  assert.equal(carryPermission(memory, CODEX), 'bypass_permissions')
  assert.equal(carryPermission(memory, CLAUDE), null, 'nobody chose full access for Claude')
  assert.equal(carryPermission(memory, BOT_PERMISSIONS), null, 'nor for a bot')
  assert.equal(movedPermission('bypass_permissions', CODEX, CLAUDE, memory), null, 'nor by going from one App to the other')
  assert.equal(movedPermission('manual', CLAUDE, CODEX, memory), 'bypass_permissions', 'and back to its own')
  assert.equal(carryPermission(pick(CODEX, 'bypass_permissions', memory), CLAUDE), 'bypass_permissions', 'a pick goes everywhere')
  assert.equal(migratePermission(null).chosen, null)

  // The build that took the old default for a choice, and stored it.
  const chosen = { app: 'codex', word: 'bypass_permissions', means: 'bypass_permissions' }
  assert.equal(carryPermission(readStored({ chosen, byApp: memory.byApp }, old), CLAUDE), null)
  assert.equal(carryPermission(readStored({ chosen, byApp: memory.byApp, picked: true }, old), CLAUDE), 'bypass_permissions')
  const plan = { app: 'claude', word: 'plan', means: 'plan' }
  assert.equal(carryPermission(readStored({ chosen: plan, byApp: { claude: 'plan', codex: 'bypass_permissions' } }, { permissions: { claude: 'plan' } }), CODEX), 'manual', 'a careful one is kept')
  assert.deepEqual(migratePermission({ permissions: { codex: 3, claude: 'plan' } }).byApp, { claude: 'plan' }, 'a value that is not a word is dropped')
  store.set('openremote-defaults', JSON.stringify({ harness: 'claude', permissions: { claude: 'plan' } }))
  assert.equal(startingPermission(CLAUDE), 'plan')
  rememberPermission('claude', 'nonsense', CLAUDE.permission_modes)
  assert.equal(store.has('openremote-last-permission'), false, 'no pick, nothing stored')
  rememberPermission('claude', 'auto', CLAUDE.permission_modes)
  assert.equal(startingPermission(CLAUDE), 'auto', 'and the next pick takes its place')
  assert.equal(loadPermission().chosen.word, 'auto')
  store.set('openremote-last-permission', 'junk{')
  assert.equal(startingPermission(CLAUDE), 'plan')
})

test('only a permission control a person uses may remember one', () => {
  const src = new URL('./', import.meta.url)
  const files = readdirSync(src, { recursive: true }).map((file) => file.replaceAll('\\', '/'))
    .filter((file) => /\.jsx?$/.test(file) && !/\.test\.js$/.test(file) && file !== 'last-permission.js')
  for (const file of files) {
    const code = readFileSync(new URL(file, src), 'utf8')
    if (!code.includes('rememberPermission(')) continue
    assert.match(file, /\.jsx$/, `${file} is not a control`)
    assert.doesNotMatch(file, /^(state|web)\/|Agents/, `${file} carries values nobody picked there`)
  }
})
