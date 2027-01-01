// What the console calls a harness. The built-in spellings are the
// product's own and cannot move; a harness a plugin provides is named by the
// daemon, which is the only side that knows it. Pure JS on purpose (no JSX
// import), so the rule is tested rather than described; the surfaces that
// print it are pinned as source text in harness-plugin-wiring.test.js.

import assert from 'node:assert/strict'
import test from 'node:test'

const { appTag, harnessLabel, harnessName } = await import('./harness-names.js')

const BUILT_IN = {
  claude: 'Claude Code',
  codex: 'Codex',
  grok: 'Grok Build',
  pi: 'Pi Agent',
  opencode: 'OpenCode',
  agy: 'Antigravity',
  kilo: 'Kilo Code',
  muse: 'Muse Code',
  freehand: 'Freehand',
  gemini: 'Gemini CLI',
  auggie: 'Auggie',
  qwen: 'Qwen Code',
  kimi: 'Kimi Code',
  kiro: 'Kiro CLI',
  devin: 'Devin CLI',
  copilot: 'GitHub Copilot',
  'cursor-agent': 'Cursor Agent',
  fx: 'FX',
  droid: 'Factory Droid',
  codebuddy: 'CodeBuddy Code',
  goose: 'Goose',
}

test('only Freehand and Muse Code are marked beta, and a name stays its own', () => {
  for (const id of Object.keys(BUILT_IN)) {
    assert.equal(appTag(id), ['freehand', 'muse'].includes(id) ? 'Beta' : null, id)
  }
  assert.equal(appTag(undefined), null)
  assert.equal(harnessLabel('freehand'), 'Freehand')
})

test('built-in names are exactly the product spellings', () => {
  for (const [id, name] of Object.entries(BUILT_IN)) {
    assert.equal(harnessName(id), name, id)
    assert.equal(harnessLabel(id), name, id)
  }
})

test('a built-in keeps its own name even when the daemon words it differently', () => {
  // A plugin cannot take a built-in id, so the daemon's name for one is only
  // ever the same harness. The map stays first so a daemon wording change
  // cannot silently rename the six.
  assert.equal(harnessLabel({ id: 'claude', name: 'Claude' }), 'Claude Code')
  assert.equal(harnessLabel('codex', [{ id: 'codex', name: 'Codex CLI' }]), 'Codex')
})

test('a harness this build has no name for is named by the daemon', () => {
  assert.equal(harnessLabel({ id: 'sample', name: 'Sample' }), 'Sample')
  // The same name, reached from an id alone and the daemon's harness list.
  assert.equal(harnessLabel('sample', [{ id: 'sample', name: 'Sample' }]), 'Sample')
})

test('the daemon name is trimmed, and a blank one says nothing', () => {
  assert.equal(harnessLabel({ id: 'sample', name: '  Sample  ' }), 'Sample')
  assert.equal(harnessLabel({ id: 'sample', name: '   ' }), 'sample')
  assert.equal(harnessLabel({ id: 'sample', name: 7 }), 'sample')
})

test('with no name to be had, an unknown id prints as it came', () => {
  assert.equal(harnessLabel('sample'), 'sample')
  assert.equal(harnessLabel({ id: 'sample' }), 'sample')
  // A list that does not hold this harness names nothing either.
  assert.equal(harnessLabel('sample', [{ id: 'claude', name: 'Claude Code' }]), 'sample')
  assert.equal(harnessLabel('sample', null), 'sample')
})

test('nothing at all has no label, so the caller can say its own words', () => {
  assert.equal(harnessLabel(null), null)
  assert.equal(harnessLabel(undefined), null)
  assert.equal(harnessLabel({}), null)
})
