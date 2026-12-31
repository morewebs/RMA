import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import {
  CANONICAL_PERMISSION_MODES,
  canonicalPermissionId,
  carriedPermissionWord,
  permissionChoices,
  permissionModeItems,
  permissionModeLabel,
  resolvePermissionWord,
} from './permission-modes.js'

test('Plan is one independent tick and switching policies keeps it on', () => {
  const rows = CANONICAL_PERMISSION_MODES.map(({ id }) => ({ w: id, plan_toggle: id === 'plan' }))
  const initial = permissionChoices(rows, 'bypass_permissions')
  assert.deepEqual(initial.map((item) => item.name), ['Manual', 'Accept edits', 'Auto', 'Bypass permissions', 'Plan'])
  assert.deepEqual(initial.filter((item) => item.toggle).map((item) => item.name), ['Plan'])
  const combined = initial.at(-1).id
  assert.equal(combined, 'plan+bypass_permissions')
  assert.equal(permissionModeLabel(rows, combined), 'Plan \u00b7 Bypass')
  assert.equal(carriedPermissionWord(rows, combined), combined)
  assert.equal(canonicalPermissionId(combined), 'plan')
  const active = permissionChoices(rows, combined)
  assert.deepEqual(active.filter((item) => item.checked).map((item) => item.name), ['Bypass permissions', 'Plan'])
  assert.equal(active.at(-1).id, 'bypass_permissions')
  assert.equal(active[2].id, 'plan+auto')
  assert.equal(permissionChoices(rows, active[2].id).at(-1).id, 'auto')
  assert.equal(permissionChoices(rows, 'plan').at(-1).id, 'manual')
  const old = rows.map(({ w }) => ({ w }))
  assert.deepEqual(permissionChoices(old, 'plan'), permissionModeItems(old))
  assert.equal(resolvePermissionWord(old, combined), 'plan')
})

test('a carried permission is the same mode, in the words of today, and never more', () => {
  const rows = CANONICAL_PERMISSION_MODES.map((mode) => ({ w: mode.id, l: mode.label }))
  for (const { id } of CANONICAL_PERMISSION_MODES) assert.equal(carriedPermissionWord(rows, id), id)
  assert.equal(carriedPermissionWord(rows, 'bypassPermissions'), 'bypass_permissions')
  assert.equal(carriedPermissionWord(rows, 'default'), 'manual')
  // These ask nothing and still refuse, so they are not Bypass.
  assert.equal(carriedPermissionWord(rows, 'never'), null)
  assert.equal(carriedPermissionWord(rows, 'dontAsk'), null)
  assert.equal(carriedPermissionWord([{ w: 'never', l: 'Never ask' }], 'never'), 'never')
  assert.equal(carriedPermissionWord([{ w: 'plan', l: 'Plan', native: true }], 'manual'), null)
  assert.equal(carriedPermissionWord(rows, null), null)
  assert.equal(carriedPermissionWord(null, 'plan'), null)
})

test('Kilo modes keep their native order and do not become approval policies', () => {
  const modes = ['Code', 'Ask', 'Debug', 'Orchestrator', 'Plan']
    .map(l => ({ w: l.toLowerCase(), l, native: true }))
  assert.deepEqual(permissionModeItems(modes).map(row => row.name), ['Code', 'Ask', 'Debug', 'Orchestrator', 'Plan'])
  assert.equal(resolvePermissionWord(modes, 'ask'), 'ask')
  assert.equal(resolvePermissionWord(modes, 'manual'), null)
  assert.equal(permissionModeLabel(modes, 'ask'), 'Ask')
})

test('canonical modes expose the four standard labels and descriptions plus Auto', () => {
  assert.deepEqual(
    CANONICAL_PERMISSION_MODES.map((m) => [m.id, m.label, m.description]),
    [
      ['manual', 'Manual', 'Always ask before making changes'],
      ['accept_edits', 'Accept edits', 'Automatically accept all file edits'],
      ['plan', 'Plan', 'Create a plan before making changes'],
      ['auto', 'Auto', 'Let AI review permissions per command'],
      ['bypass_permissions', 'Bypass permissions', 'Accepts all permissions'],
    ],
  )
})

test('canonical daemon rows pass through in order with Auto only where advertised', () => {
  const withAuto = permissionModeItems([
    { w: 'manual', l: 'Manual', d: 'Always ask before making changes' },
    { w: 'accept_edits', l: 'Accept edits', d: 'Automatically accept all file edits' },
    { w: 'plan', l: 'Plan', d: 'Create a plan before making changes' },
    { w: 'auto', l: 'Auto', d: 'Let AI review permissions per command' },
    { w: 'bypass_permissions', l: 'Bypass permissions', d: 'Accepts all permissions' },
  ])
  assert.deepEqual(
    withAuto.map((i) => ({ id: i.id, name: i.name, detail: i.detail })),
    [
      { id: 'manual', name: 'Manual', detail: 'Always ask before making changes' },
      { id: 'accept_edits', name: 'Accept edits', detail: 'Automatically accept all file edits' },
      { id: 'plan', name: 'Plan', detail: 'Create a plan before making changes' },
      { id: 'auto', name: 'Auto', detail: 'Let AI review permissions per command' },
      { id: 'bypass_permissions', name: 'Bypass permissions', detail: 'Accepts all permissions' },
    ],
  )

  const withoutAuto = permissionModeItems([
    { w: 'manual', l: 'Manual' },
    { w: 'accept_edits', l: 'Accept edits' },
    { w: 'plan', l: 'Plan' },
    { w: 'bypass_permissions', l: 'Bypass permissions' },
  ])
  assert.deepEqual(
    withoutAuto.map((i) => i.name),
    ['Manual', 'Accept edits', 'Plan', 'Bypass permissions'],
  )
})

test('legacy or remote daemon vocabularies translate into canonical UI modes while preserving wire ids', () => {
  const legacyClaude = [
    { w: 'default', l: 'Ask for approval' },
    { w: 'acceptEdits', l: 'Apply edits' },
    { w: 'bypassPermissions', l: 'Skip approvals' },
    { w: 'plan', l: 'Plan only' },
  ]
  const claudeItems = permissionModeItems(legacyClaude)
  assert.deepEqual(
    claudeItems.map((i) => [i.id, i.name, i.detail]),
    [
      ['default', 'Manual', 'Always ask before making changes'],
      ['acceptEdits', 'Accept edits', 'Automatically accept all file edits'],
      ['plan', 'Plan', 'Create a plan before making changes'],
      ['bypassPermissions', 'Bypass permissions', 'Accepts all permissions'],
    ],
  )

  const legacyGrok = [
    { w: 'default', l: 'Ask for approval' },
    { w: 'acceptEdits', l: 'Apply edits' },
    { w: 'auto', l: 'Auto-approve' },
    { w: 'dontAsk', l: 'Never ask' },
    { w: 'bypassPermissions', l: 'Skip approvals' },
    { w: 'plan', l: 'Plan only' },
  ]
  const grokItems = permissionModeItems(legacyGrok)
  assert.deepEqual(
    grokItems.map((i) => [i.id, i.name]),
    [
      ['default', 'Manual'],
      ['acceptEdits', 'Accept edits'],
      ['plan', 'Plan'],
      ['auto', 'Auto'],
      ['bypassPermissions', 'Bypass permissions'],
    ],
  )
  // Both dontAsk and bypassPermissions collapse into Bypass permissions.
  assert.equal(resolvePermissionWord(legacyGrok, 'dontAsk'), 'bypassPermissions')

  const legacyCodex = [
    { w: 'untrusted', l: 'Ask first' },
    { w: 'on-failure', l: 'Ask when it fails' },
    { w: 'on-request', l: 'Ask as needed' },
    { w: 'never', l: 'Never ask' },
  ]
  const codexItems = permissionModeItems(legacyCodex)
  assert.deepEqual(
    codexItems.map((i) => [i.id, i.name]),
    [
      ['untrusted', 'Manual'],
      ['on-request', 'Accept edits'],
      ['never', 'Bypass permissions'],
    ],
  )
})

test('plugin manifest auto without bypass label "Run without asking" maps to Bypass permissions', () => {
  const pluginModes = [
    { w: 'ask', l: 'Ask first' },
    { w: 'auto', l: 'Run without asking' },
  ]
  const items = permissionModeItems(pluginModes)
  assert.deepEqual(
    items.map((i) => [i.id, i.canonical, i.name]),
    [
      ['ask', 'manual', 'Manual'],
      ['auto', 'bypass_permissions', 'Bypass permissions'],
    ],
  )
})

test('resolvePermissionWord and permissionModeLabel bridge legacy saved values onto canonical rows', () => {
  const canonicalClaude = [
    { w: 'manual', l: 'Manual' },
    { w: 'accept_edits', l: 'Accept edits' },
    { w: 'plan', l: 'Plan' },
    { w: 'auto', l: 'Auto' },
    { w: 'bypass_permissions', l: 'Bypass permissions' },
  ]
  assert.equal(resolvePermissionWord(canonicalClaude, 'default'), 'manual')
  assert.equal(resolvePermissionWord(canonicalClaude, 'acceptEdits'), 'accept_edits')
  assert.equal(resolvePermissionWord(canonicalClaude, 'bypassPermissions'), 'bypass_permissions')
  assert.equal(resolvePermissionWord(canonicalClaude, 'on-request'), 'accept_edits')
  assert.equal(resolvePermissionWord(canonicalClaude, 'auto'), 'auto')
  assert.equal(resolvePermissionWord([], 'manual'), null)

  // OpenCode has no Auto mode, so saved `auto` does not falsely match.
  const canonicalOpenCode = canonicalClaude.filter((m) => m.w !== 'auto')
  assert.equal(resolvePermissionWord(canonicalOpenCode, 'auto'), null)

  assert.equal(permissionModeLabel(canonicalClaude, 'bypassPermissions'), 'Bypass permissions')
  assert.equal(permissionModeLabel(canonicalClaude, null, 'manual'), 'Manual')
  assert.equal(permissionModeLabel([], 'acceptEdits'), 'Accept edits')
  assert.equal(permissionModeLabel([], null, null), 'App default')
  assert.equal(canonicalPermissionId('dontAsk'), 'bypass_permissions')
})

test('all permission pickers translate backend modes through permissionChoices', () => {
  for (const file of ['NewChat.jsx', 'ChatView.jsx', 'settings-pages/NewChatsStart.jsx', 'AgentsSection.jsx', 'AutomationForm.jsx']) {
    const src = readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')
    assert.match(src, /permissionChoices\(/, `${file} translates permission modes`)
  }
})

test('composer pickers say their value without a caret, and permission carries its icon instead of a prefix', () => {
  const model = readFileSync(new URL('./models/ModelButton.jsx', import.meta.url), 'utf8')
  for (const file of ['NewChat.jsx', 'ChatView.jsx']) {
    const page = readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')
    for (const kind of ['model', 'permission']) {
      const src = kind === 'model' ? model : page
      const idx = src.indexOf(`data-picker="${kind}"`)
      assert.ok(idx >= 0, `${file} has data-picker="${kind}"`)
      const btnStart = src.lastIndexOf('<button', idx)
      const btnEnd = src.indexOf('</button>', idx)
      const button = src.slice(btnStart, btnEnd)
      assert.match(button, /nc-meta--picker/, `${file} ${kind} uses nc-meta--picker`)
      // One caret per picker made the row read as three arrows.
      assert.doesNotMatch(button, /<CaretDown/, `${file} ${kind} draws no caret`)
      assert.doesNotMatch(button, /: 'Model'\}/, `${file} names a model, not the word Model`)
      if (kind === 'permission') {
        assert.match(button, /<PermissionIcon mode=/, `${file} permission says what kind of choice it is`)
        assert.doesNotMatch(button, /'Permission: '|Permission:\s*\{permissionLabel\}/, `${file} permission button omits visible "Permission: " prefix`)
      }
    }
  }
})

test('every permission menu carries the same icons as its trigger', () => {
  const icon = readFileSync(new URL('./PermissionIcon.jsx', import.meta.url), 'utf8')
  assert.match(icon, /export function permissionPickerIcon\(item\)/)
  assert.match(icon, /mode=\{item\.canonical \?\? item\.id\}/)
  for (const file of ['NewChat.jsx', 'ChatView.jsx', 'settings-pages/NewChatsStart.jsx', 'AgentsSection.jsx', 'AutomationForm.jsx']) {
    const src = readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')
    assert.match(src, /import[^\n]*permissionPickerIcon[^\n]*PermissionIcon\.jsx/, `${file} imports the menu icon`)
    assert.match(src, /renderIcon[=:]?\s*\{?\s*permissionPickerIcon/, `${file} renders it in its permission menu`)
  }
  const css = readFileSync(new URL('./pickermenu.css', import.meta.url), 'utf8')
  assert.match(css, /\.nc-permission-icon ~ \.nc-item-detail \{[^}]*margin-left: 22px/)
})

test('an App that cannot ask says so in its picker', () => {
  const items = permissionModeItems([
    { w: 'manual', l: 'Manual', d: "Refuses what needs permission, as this App can't ask you" },
    { w: 'auto', l: 'Auto' },
  ])
  assert.equal(items[0].detail, "Refuses what needs permission, as this App can't ask you")
  assert.equal(items[1].detail, 'Let AI review permissions per command')
})
