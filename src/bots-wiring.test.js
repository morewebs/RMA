// Wiring checks for the standalone OpenRemote Bots UI bundle:
// modal family contract, PickerMenu usage (no native <select>), App naming
// rule, dual reduced-motion gating, flat styling, StrictMode-safe persistence,
// and zero em dashes across all owned files.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { stringLiterals } from './console-sources.js'

const source = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')

const JSX_FILES = [
  'BotsView.jsx',
  'BotList.jsx',
  'BotConversation.jsx',
  'BotStart.jsx',
  'BotCreate.jsx',
  'BotRun.jsx',
  'BotDetails.jsx',
  'BotGuard.jsx',
  'BotGroups.jsx',
  'BotQuestions.jsx',
  'BotsBadge.jsx',
  'BotTemplateGallery.jsx',
  'BotEditorModal.jsx',
  'BotSchedule.jsx',
]

const ALL_FILES = [
  ...JSX_FILES, 'bots.js', 'bots.css', 'bots-place.css', 'bots.test.js', 'bots-wiring.test.js',
  'bot-chats.js', 'bot-names.js', 'bot-run.js', 'bot-starters.js', 'use-bot-desk.js',
]

test('BotEditorModal follows the dv-modal family and shared dialog Esc layer', () => {
  const modal = source('BotEditorModal.jsx')
  assert.match(modal, /import '\.\/devices\.css'/)
  assert.match(modal, /className="dv-modal-backdrop"/)
  assert.match(modal, /className="dv-modal bt-modal"/)
  assert.match(modal, /className="dv-modal-head"/)
  assert.match(modal, /className="dv-modal-title"/)
  assert.match(modal, /className="dv-modal-close"/)
  assert.match(modal, /role="dialog"/)
  assert.match(modal, /aria-modal="true"/)
  assert.match(modal, /e\.target === e\.currentTarget/)
  assert.match(modal, /useBack\(open, onClose\)/)
  assert.match(modal, /useDialog\(panelRef, onClose, \{ open, esc: !picker \}\)/)
  assert.doesNotMatch(modal, /window\.addEventListener\(\s*'keydown'/)
  assert.match(modal, /import PickerMenu from '\.\/PickerMenu\.jsx'/)
  assert.match(modal, /import Toggle from '\.\/Toggle\.jsx'/)
  // All five configuration tabs are wired.
  for (const tabId of ['soul', 'memory', 'connectors', 'acl', 'import']) {
    assert.match(modal, new RegExp(`id: '${tabId}'`), `tab ${tabId} declared`)
  }
})

test('the list, the conversation, the panel and the gallery render what they promise', () => {
  const view = source('BotsView.jsx')
  assert.match(view, /orderBots\(/)
  assert.match(view, /MAX_HANDOFF_HOPS/)
  // Persistence runs via workspaceRef outside React setState updater callbacks.
  assert.match(view, /workspaceRef\.current = next\s+setWorkspace\(next\)/)
  assert.doesNotMatch(view, /setWorkspace\(\([^)]*\)\s*=>[\s\S]{0,120}saveLocalBotsState/)
  // A bot is talked to here: no way from Bots to the new chat page.
  assert.doesNotMatch(view, /launchPromptInNewChat|onStartChat|goView\('new'\)|onNavigate\('new'\)/)

  const list = source('BotList.jsx')
  assert.match(list, /Groups/)
  assert.match(list, /Show hidden/)
  assert.match(source('bot-chats.js'), /Needs you/)

  const details = source('BotDetails.jsx')
  assert.match(details, /from '\.\/row-confirm\.js'/)
  assert.match(details, /Open work/)
  const rows = [...details.matchAll(/\{ id: '([a-z]+)', icon: /g)].map((match) => match[1])
  assert.equal(rows[0], 'app', 'App and model come first')

  const guard = source('BotGuard.jsx')
  assert.match(guard, /GUARD_PRECEDENCE/)
  assert.match(guard, /requiresExternalExposureWarning/)

  const questions = source('BotQuestions.jsx')
  assert.match(questions, /Needs you/)
  assert.match(questions, /className="bt-reply-chip"/)

  const gallery = source('BotTemplateGallery.jsx')
  assert.match(gallery, /STARTER_TEMPLATES/)
  assert.match(gallery, /TEMPLATE_CATEGORIES/)
  assert.match(gallery, /filterTemplates\(/)
})

test('no Bots JSX component renders a native select or says harness in user-facing copy', () => {
  const allowedLiterals = new Set([
    './harness-manager.js',
    './harness-names.js',
    'harness_native',
    'harness_id',
    // The name of the composer's App picker, which its own code looks for.
    'harness',
  ])
  for (const file of JSX_FILES) {
    const text = source(file)
    assert.doesNotMatch(text, /<select\b/, `${file} must use PickerMenu instead of <select>`)
    const jsxStart = text.indexOf('return (')
    const jsx = jsxStart >= 0 ? text.slice(jsxStart) : text
    for (const match of jsx.matchAll(/(?<!=)>([^<>{]+)</g)) {
      assert.doesNotMatch(match[1], /\bharness(?:es)?\b/i, `${file} visible text must say App: ${match[1]}`)
    }
    for (const value of stringLiterals(text)) {
      if (allowedLiterals.has(value)) continue
      assert.doesNotMatch(value, /\bharness(?:es)?\b/i, `${file} literal must say App: ${value}`)
    }
  }
})

test('bots.css uses dark tokens, zero shadows, and respects reduced motion twice', () => {
  const css = source('bots.css')
  assert.match(css, /var\(--bg-app\)/)
  assert.match(css, /var\(--bg-side\)/)
  assert.match(css, /var\(--focus-ring\)/)
  assert.match(css, /var\(--green\)/)
  assert.match(css, /var\(--font-mono\)/)
  assert.doesNotMatch(css, /box-shadow/)
  assert.match(css, /@media \(prefers-reduced-motion: no-preference\)/)
  assert.match(css, /html:not\(\[data-reduce-motion\]\)/)
  assert.match(css, /@media \(prefers-reduced-motion: reduce\)/)
  assert.match(css, /html\[data-reduce-motion\]/)
})

test('zero em dashes (U+2014) appear in any Bots UI file', () => {
  for (const file of ALL_FILES) {
    assert.equal(source(file).includes('\u2014'), false, `${file} contains an em dash`)
  }
})

test('v2 backend, Vault, delegation, daemon questions, lifecycle, Guard/Boundaries/What-If, and Group chat controls are wired', () => {
  const modal = source('BotEditorModal.jsx')
  assert.match(modal, /AGUI_FRAMEWORK_PRESETS/)
  assert.match(modal, /Remote AG-UI \/ Mastra/)
  assert.match(modal, /Test connection/)
  assert.match(modal, /Who this Bot can ask/)
  assert.match(modal, /Isolated computer/)
  assert.match(modal, /Store in Vault/)
  assert.match(modal, /onSetSecret/)

  const questions = source('BotQuestions.jsx')
  assert.match(questions, /onRespondQuestion/)
  assert.match(questions, /onDismissQuestion/)

  const details = source('BotDetails.jsx')
  assert.match(details, /onDuplicate/)
  assert.match(details, /onToggleHide/)
  assert.match(details, /onResetMemory/)
  assert.match(details, /Confirm reset memory/)
  assert.match(details, /Can ask:/)

  const guard = source('BotGuard.jsx')
  assert.match(guard, /onSaveGuardRules/)
  assert.match(guard, /onTranslateBoundary/)
  assert.match(guard, /onCheckWhatIf/)
  assert.match(guard, /onExportAuditCsv/)
  assert.match(guard, /Audit CSV/)

  const view = source('BotsView.jsx')
  assert.match(view, /client\.undoMemory/)
  assert.match(view, /client\.duplicateBot/)
  assert.match(view, /client\.resetMemory/)
  assert.match(view, /client\.updatePreferences/)
  assert.match(view, /client\.respondQuestion/)
  assert.match(view, /client\.dismissQuestion/)
  assert.match(view, /client\.saveGuardRules/)
  assert.match(view, /client\.saveGroup/)
  assert.match(view, /client\.deleteGroup/)
  assert.match(source('BotGroups.jsx'), /Open group chat/)
  // Every save says where the model comes from, so a default source cannot take it over.
  assert.equal(source('bots.js').match(/default_model_connection_id: cfg\.backend \? null/g)?.length, 2)
  assert.doesNotMatch(modal, /More options/)
})

test('with the panel open, the text beside the workers counts the panel\'s width', () => {
  const css = source('bots-place.css')
  assert.match(css, /\.bp-conv\.has-panel \.chatview\.has-workers \.cv-thread \{\s*--island: [^;]*100cqw - var\(--bp-panel\)/)
})
