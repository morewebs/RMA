import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { OPENREMOTE_COMMANDS, ownCommands } from './composer-menus.js'
import { boldRange, commandRank, effortStep, restingRows, slashRows, typedRows, withoutSlash } from './slash-menu.js'

const source = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')
const labels = (rows) => rows.map((row) => row.label)
const act = () => {}

const commands = [
  { name: 'mcp__docs__search', source: 'mcp', route: 'native', kind: 'command' },
  { name: 'notes:jot', source: 'plugin', route: 'native', kind: 'skill' },
  { name: 'deep-research', source: 'harness', kind: 'skill', description: 'Research a question' },
  { name: 'ship', source: 'custom', route: 'native', kind: 'command', description: 'Ship it. More text.' },
  { name: 'compact', source: 'builtin', route: 'native', kind: 'command', description: 'Free context' },
  { name: 'clear', aliases: ['reset'], source: 'builtin', route: 'console', action: 'new', kind: 'command', description: 'Start again' },
  { name: 'model', source: 'builtin', route: 'native', kind: 'command' },
  { name: 'theme', source: 'builtin', route: 'refuse', kind: 'command', available: false, why: 'only works in the terminal' },
  { name: '__internal', source: 'builtin' },
]

const panel = {
  revert: act, copy: act, export: act, newChat: act,
  model: { value: 'Opus 5.6', open: act },
  effort: { tiers: ['low', 'high'], value: 'low', set: act },
  fast: { on: true, set: act },
  permission: { value: 'Manual', open: act },
}

test('with only a slash the panel lists what the chat can do, in its groups', () => {
  const rows = restingRows({ panel, commands, own: ownCommands() })
  assert.deepEqual([...new Set(rows.map((row) => row.group))], ['Chat', 'Model', 'Commands'])
  assert.deepEqual(labels(rows).slice(0, 8), [
    'Revert turn', 'Copy last answer', 'Export', 'New chat',
    'Switch model', 'Effort', 'Fast', 'Permission',
  ])
  assert.equal(rows.find((row) => row.id === 'model').value, 'Opus 5.6')
  assert.equal(rows.find((row) => row.id === 'fast').on, true)
  // The App's own, then custom, skills, plugins and MCP prompts.
  assert.deepEqual(rows.slice(8).map((row) => [row.label, row.origin]), [
    ['/compact', null], ['/ship', 'Custom'], ['/deep-research', 'Skill'], ['/notes:jot', 'Plugin'], ['/mcp__docs__search', 'MCP'],
  ])
})

test('a synced skill appears once and cannot bury /compact on an older machine', () => {
  // Older machines report Codex skills as commands, ahead of the built-ins.
  const skill = { name: 'computer-use', source: 'harness', kind: 'command', description: 'First copy' }
  const list = [
    skill,
    ...Array(80).fill({ ...skill, description: 'Other copy' }),
    { name: 'review', source: 'builtin', route: 'driver' },
    { name: 'compact', source: 'builtin', route: 'driver' },
  ]
  const rows = slashRows('', { commands: list, panel })
  const names = labels(rows.filter((row) => row.kind === 'command'))
  assert.equal(names[0], '/compact')
  assert.equal(names.filter((name) => name === '/computer-use').length, 1)
  const matches = slashRows('comp', { commands: list })
  assert.deepEqual(labels(matches), ['/compact', '/computer-use'])
  assert.equal(matches[1].detail, 'First copy')
})

test('what the App, the model or the chat cannot do has no row at rest', () => {
  const rows = restingRows({
    panel: { copy: null, model: panel.model, effort: { tiers: [], value: null, set: act }, fast: null, permission: null },
    commands, inChat: false,
  })
  assert.deepEqual(labels(rows).slice(0, 2), ['Switch model', '/compact'])
  assert.ok(!labels(rows).includes('/theme'), 'a refused command waits until it is typed')
})

test('an App with no commands still has those of RMA', () => {
  const rows = restingRows({ own: ownCommands() })
  assert.ok(labels(rows).includes('/status'))
  assert.ok(rows.every((row) => row.group === 'Commands'))
})

test('typing ranks the exact name, its start, its inside, then other names and the description', () => {
  const list = [
    { name: 'recompile', description: '' },
    { name: 'shrink', description: 'Like compile, smaller' },
    { name: 'compiler', description: '' },
    { name: 'compile', description: '' },
    { name: 'build', aliases: ['compile-all'], description: '' },
  ]
  assert.deepEqual(labels(typedRows('compile', { commands: list })), ['/compile', '/compiler', '/recompile', '/build', '/shrink'])
  assert.equal(typedRows('compile', { commands: list }).find((row) => row.label === '/build').also, '/compile-all')
})

test('/compac finds compact first, and scattered letters find nothing', () => {
  const list = [...commands, { name: 'code-map-pack', description: '' }, { name: 'security-review', description: '' }]
  const rows = typedRows('compac', { commands: list, own: ownCommands() })
  assert.deepEqual(labels(rows), ['/compact'])
  assert.equal(rows[0].group, 'Slash commands')
  assert.equal(commandRank('sr', { name: 'security-review' }), 0)
  assert.equal(commandRank('it', { name: 'x', description: 'Ship it' }), 0, 'two letters are in most sentences')
})

test('a refused command shows only when typed, last, with its reason', () => {
  const rows = typedRows('the', { commands: [...commands, { name: 'other', description: '' }] })
  assert.deepEqual(rows.map((row) => [row.label, row.disabled]), [['/other', false], ['/theme', true]])
  assert.equal(rows[1].why, 'only works in the terminal')
})

test('RMA answers for a name the App has too, and chat commands wait for a chat', () => {
  const model = typedRows('model', { commands, own: ownCommands() }).filter((row) => row.label === '/model')
  assert.deepEqual(model.map((row) => row.detail), ['Switch the model for this chat'])
  assert.deepEqual(labels(typedRows('clear', { commands, own: ownCommands({ inChat: false }), inChat: false })), [])
  assert.deepEqual(labels(typedRows('clear', { commands })), ['/clear'])
})

test('a list that did not load says so, at rest and while typing', () => {
  for (const query of ['', 'mod']) {
    const last = slashRows(query, { own: ownCommands(), unavailable: 'Commands did not load.' }).at(-1)
    assert.equal(last.detail, 'Commands did not load.')
    assert.equal(last.disabled, true)
  }
})

test('the letters that match are bold', () => {
  assert.deepEqual(boldRange('/compact', 'compac'), { start: 1, end: 7 })
  assert.deepEqual(boldRange('/recompile', 'COMP'), { start: 3, end: 7 })
  assert.equal(boldRange('/ship', 'free'), null)
  assert.equal(boldRange('/ship', ''), null)
})

test('Left and Right step the effort, and are the text’s on every other row', () => {
  const row = { kind: 'slider', tiers: ['low', 'medium', 'high'], value: 'medium' }
  assert.deepEqual(effortStep(row, 'ArrowRight'), { tier: 'high' })
  assert.deepEqual(effortStep(row, 'ArrowLeft'), { tier: 'low' })
  assert.deepEqual(effortStep({ ...row, value: 'high' }, 'ArrowRight'), { tier: null })
  assert.deepEqual(effortStep({ ...row, value: null }, 'ArrowRight'), { tier: 'low' })
  assert.equal(effortStep(row, 'ArrowDown'), null)
  assert.equal(effortStep({ kind: 'switch' }, 'ArrowRight'), null)
})

test('a row that acts takes the slash out of the message', () => {
  assert.deepEqual(withoutSlash('/', { start: 0, end: 1 }), { text: '', caret: 0 })
  assert.deepEqual(withoutSlash('look at / this', { start: 8, end: 9 }), { text: 'look at  this', caret: 8 })
})

test('/btw is the App’s: RMA has no such command and opens nothing for it', () => {
  assert.ok(!OPENREMOTE_COMMANDS.some((c) => c.name === 'btw'))
  for (const file of ['ChatView.jsx', 'ChatHeader.jsx', 'ChatWindowShell.jsx', 'BotConversation.jsx']) {
    assert.doesNotMatch(source(file), /SideChat|side-chat|btw/i, file)
  }
})

test('the menu wears the shared shell and moves only inside both reduced-motion switches', () => {
  const css = source('slash-menu.css')
  for (const token of ['--surface-menu', '--menu-edge', '--menu-shadow']) assert.ok(css.includes(`var(${token})`), token)
  assert.doesNotMatch(css.replace(/@media \(prefers-reduced-motion: no-preference\) \{[\s\S]*\n\}/, ''), /animation|transition/)
  assert.equal((css.match(/html:not\(\[data-reduce-motion\]\)/g) ?? []).length, 3)
})
