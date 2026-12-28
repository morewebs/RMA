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
  'BotImport.jsx',
  'BotLook.jsx',
  'BotMemory.jsx',
  'BotConnections.jsx',
  'BotServer.jsx',
  'bot-panel-parts.jsx',
  'BotSchedule.jsx',
  'BotRoutines.jsx',
  'RoutineList.jsx',
  'RoutineEditor.jsx',
  'RoundUp.jsx',
]

const ALL_FILES = [
  ...JSX_FILES, 'bots.js', 'bots.css', 'bots-place.css', 'bot-panel.css', 'bots.test.js', 'bots-wiring.test.js',
  'bot-chats.js', 'bot-names.js', 'bot-run.js', 'bot-starters.js', 'routines.js', 'routines.css', 'use-bot-desk.js',
]

test('the import window follows the dv-modal family and the shared dialog Esc layer', () => {
  const modal = source('BotImport.jsx')
  assert.match(modal, /import '\.\/devices\.css'/)
  for (const cls of ['dv-modal-backdrop', 'dv-modal bt-modal', 'dv-modal-head', 'dv-modal-title', 'dv-modal-close']) {
    assert.ok(modal.includes(`className="${cls}"`), cls)
  }
  assert.match(modal, /role="dialog" aria-modal="true"/)
  assert.match(modal, /event\.target === event\.currentTarget/)
  assert.match(modal, /useBack\(true, onClose\)/)
  assert.match(modal, /useDialog\(panelRef, onClose, \{ open: true, esc: true \}\)/)
  assert.doesNotMatch(modal, /window\.addEventListener\(\s*'keydown'/)
})

test('a bot has one place for its settings: the panel, one step at a time', () => {
  const view = source('BotsView.jsx')
  const details = source('BotDetails.jsx')
  // No second editor that could say something else.
  assert.doesNotMatch(view, /EditorModal|onEdit=/)
  // The pencil changes the name, the face and the handle, and nothing else.
  assert.match(details, /title="Edit name and face" data-step="look" onClick=\{\(\) => onSection\('look'\)\}/)
  assert.match(source('BotLook.jsx'), /onSave\(\{ config: \{ name, avatar: draft\.avatar, handle: handle\.value \} \}\)/)
  for (const screen of ['look', 'app/server', 'memory/history', 'connections/who']) {
    assert.ok(details.includes(`section === '${screen}'`), screen)
  }
  // Each screen saves over the bot as it is now, not as it was drawn.
  assert.match(view, /const now = workspaceRef\.current\.bots\.find\(\(item\) => item\.config\.id === id\)[\s\S]{0,120}saveBundle\(\{ \.\.\.now, \.\.\.patch/)
  // Back, with a button, with Escape and on a phone, is one step.
  assert.match(details, /const back = \(\) => onSection\(parent\)/)
  assert.match(details, /event\.key !== 'Escape' \|\| !section/)
  assert.match(view, /stepsIn\.length > 1, \(\) => setPanel\(\{ section: stepsIn\[0\] \}\)/)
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
  assert.match(css, /var\(--focus-ring\)/)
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
  const server = source('BotServer.jsx')
  assert.match(server, /AGUI_FRAMEWORK_PRESETS/)
  assert.match(server, /Test connection/)
  assert.match(server, /vault\.set\(ref, header\)/)
  const connections = source('BotConnections.jsx')
  assert.match(connections, /Bots it can ask for help/)
  assert.match(connections, /requiresExternalExposureWarning/)
  assert.match(connections, /checkBotAccess\(acl,/)
  assert.match(connections, /type="password"/)
  assert.match(connections, /vault\.set\(entry\[key\], secrets\[key\]\)/)
  assert.match(connections, /vault\.remove\(/)
  // Only what the daemon reads is offered; a dead one can only be deleted.
  assert.match(connections, /const PLACES = CONNECTOR_SPECS\.filter\(\(spec\) => spec\.delivers\)/)
  assert.match(connections, /'Not working yet'/)
  assert.match(connections, /const refs = refsOnlyUsedBy\(allBots, bot\.config\.id, at\)[\s\S]*for \(const ref of refs\) await vault\.remove\(ref\)\s+await onSave/)
  assert.doesNotMatch(source('BotTemplateGallery.jsx'), /recommended_connectors|Works with/)

  const questions = source('BotQuestions.jsx')
  assert.match(questions, /onRespondQuestion/)
  assert.match(questions, /onDismissQuestion/)

  const details = source('BotDetails.jsx')
  assert.match(details, /onDuplicate/)
  assert.match(details, /onToggleHide/)
  assert.match(details, /onResetMemory/)
  assert.match(details, /Confirm reset memory/)
  // The folder limit shows where it is held, and where it is on so it can be turned off.
  assert.match(details, /\(limit\.offer \|\| limit\.on\) && <div className="bp-switch-row">/)
  assert.match(details, /isolated_computer: !limit\.on, folder_limit_answered: true/)

  const guard = source('BotGuard.jsx')
  assert.match(guard, /onSaveGuardRules/)
  assert.match(guard, /onTranslateBoundary/)
  assert.match(guard, /onCheckWhatIf/)
  assert.match(guard, /onExportAuditCsv/)
  assert.match(guard, /Download the record/)
  // It says what it does not watch: what the App does goes by its permission.
  assert.match(guard, /Files and commands inside its App follow its permission/)

  const view = source('BotsView.jsx')
  // A bot limited before the limit did anything is asked about, also in a group.
  assert.match(view, /\(bot \? \[bot\] : crew\?\.members \?\? NO_ROWS\)\.map[\s\S]*limitNotice\([\s\S]*onKeep=\{\(\) => answer\(true\)\} onTurnOff=\{\(\) => answer\(false\)\}/)
  // Text on the page, not a card.
  const notice = source('BotQuestions.jsx').split('export function FolderLimitNotice')[1].split('export default')[0]
  assert.doesNotMatch(notice, /bp-card|bt-reply-chip/)
  const rules = ['bots.css', 'bots-place.css', 'bot-panel.css'].flatMap((file) => source(file).match(/^\s*\.bp-once[^\n]*/gm) ?? [])
  assert.ok(rules.length > 0)
  for (const rule of rules) assert.doesNotMatch(rule, /border|background|box-shadow|padding/)
  assert.match(view, /isolated_computer, folder_limit_answered: true/)
  assert.match(details, /groupLimit\(members\)/)
  assert.match(view, /client\.undoMemory\(id, now, \{ snapshotId \}\)/)
  assert.match(view, /list: client\.listSecretRefs, set: client\.setSecret, remove: client\.deleteSecret/)
  assert.match(view, /client\.testConnection/)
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
})

test('with the panel open, the text beside the workers counts the panel\'s width', () => {
  const css = source('bots-place.css')
  assert.match(css, /\.bp-conv\.has-panel \.chatview\.has-workers \.cv-thread \{\s*--island: [^;]*100cqw - var\(--bp-panel\)/)
})

test('the @ list in New chat offers bots, and only where one can take the message', () => {
  const chat = readFileSync(new URL('./NewChat.jsx', import.meta.url), 'utf8')
  assert.match(chat, /useComposerMenus\(\{[\s\S]{0,400}bots: !paired && !planOnlyTalks && !botTarget/)
})

test('routines have one list and one editor, in the panel and in Automations', () => {
  const panel = source('BotDetails.jsx')
  const all = source('BotRoutines.jsx')
  for (const place of [panel, all]) {
    assert.match(place, /<RoutineList /)
    assert.match(place, /<RoutineEditor /)
    assert.match(place, /<RoutineFindings /)
  }
  // Each leads to the other: the bot's own routines, and every bot's.
  assert.match(all, /botPanelRequest\.send\(\{ bot: id, section: 'routines' \}\)/)
  assert.match(source('BotsView.jsx'), /botPanelRequest\.follow\(show\)/)
  assert.match(panel, /routinesRequest\.send\(true\); onAutomations\(\)/)
  assert.match(source('AutomationsView.jsx'), /routinesRequest\.follow\(show\)/)
})

test('routines are called routines, whatever the machine keeps them as', () => {
  for (const file of ['BotRoutines.jsx', 'RoutineList.jsx', 'RoutineEditor.jsx', 'RoundUp.jsx', 'BotDetails.jsx']) {
    const shown = source(file).replace(/\/chief-of-staff[\w/-]*|chief_of_staff/g, '')
    assert.doesNotMatch(shown, /Chief of Staff|[Pp]roactive check|Pick @Bot|>\s*Goal/, file)
  }
})

test('a sentence never takes back what was set by hand in the routine editor', () => {
  const editor = source('RoutineEditor.jsx')
  assert.match(editor, /if \(byHand\.current \|\| !sentence\) return null/)
  assert.match(editor, /if \(reading\.current !== asked \|\| byHand\.current\) return null/)
  assert.match(editor, /const patch = await read\(\)/)
})
