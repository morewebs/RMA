// Unit and wiring tests for the RMA Bot Surfaces bundle:
// - RoutineBox pure helpers (5-band grouping, sentence formatting, NL read copy)
// - MemoryView pure helpers (review-gate partitioning, scope + search filtering)
// - ArtifactPanel pure helpers (drawer width clamping, keyboard resize steps,
//   6 typed kinds, strict page iframe sandbox + CSP security, SVG sanitization)
// - ApprovalCard pure helpers (4-option vs handoff-only decisions, 6 semantic kinds)
// - Wiring invariants across all new/modified files (zero <select>, zero box-shadow,
//   zero em dashes, dual reduced-motion gating, App naming compliance).

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'

const source = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')

const NEW_JSX_FILES = [
  'RoutineBox.jsx',
  'MemoryView.jsx',
  'ArtifactPanel.jsx',
  'ApprovalCard.jsx',
]

const OWNED_FILES = [
  ...NEW_JSX_FILES,
  'BotSurfaces.css',
  'bot-surfaces.test.js',
  'App.jsx',
  'NewChat.jsx',
  'ChatView.jsx',
  'AutomationsView.jsx',
]

// Extracts the pure-JS helper block from each JSX component and imports it as
// a real ESM module so tests execute the exact exported functions under Node.
const pureCache = new Map()
async function loadPureExports(file) {
  if (pureCache.has(file)) return pureCache.get(file)
  const text = source(file)
  const startMark = '// ---- Pure helpers (tested directly in src/bot-surfaces.test.js) ----'
  const start = text.indexOf(startMark)
  assert.ok(start >= 0, `${file} must mark its pure helpers block`)
  const endCandidates = [
    text.indexOf('// ---- React component ----', start),
    text.indexOf('// ---- Sub-renderers', start),
  ].filter((idx) => idx > start)
  assert.ok(endCandidates.length > 0, `${file} must delimit the end of its pure helpers block`)
  const end = Math.min(...endCandidates)
  const pureCode = text.slice(start, end)
  const mod = await import(`data:text/javascript;base64,${Buffer.from(pureCode, 'utf8').toString('base64')}`)
  pureCache.set(file, mod)
  return mod
}

// ---- 1. RoutineBox pure helpers ----

test('RoutineBox groupRoutineBands sorts unified items into the exact 5 priority bands', async () => {
  const { groupRoutineBands, ROUTINE_BANDS } = await loadPureExports('RoutineBox.jsx')
  assert.deepEqual(
    ROUTINE_BANDS.map((b) => b.label),
    ['Running', 'Warning', 'Scheduled', 'Event / Manual', 'Paused / Done'],
  )

  const grouped = groupRoutineBands([
    { id: 'r-paused', kind: 'routine', name: 'Old report', enabled: false, band: 'off_or_done' },
    { id: 'r-later', kind: 'routine', name: 'Evening summary', enabled: true, band: 'scheduled_on', next_fire_at_ms: 2000 },
    { id: 'r-soon', kind: 'routine', name: 'Morning brief', enabled: true, band: 'scheduled_on', next_fire_at_ms: 1000 },
    { id: 'r-warn', kind: 'routine', name: 'Broken sync', enabled: true, last_error: 'HTTP 500' },
    { id: 'r-run', kind: 'routine', name: 'Live triage', enabled: true, running: true },
    { id: 'g-active', kind: 'goal', name: 'Cut CI time', enabled: true, band: 'event_or_manual' },
  ])

  assert.equal(grouped.length, 5)
  assert.deepEqual(grouped[0].items.map((x) => x.id), ['r-run'])
  assert.deepEqual(grouped[1].items.map((x) => x.id), ['r-warn'])
  assert.deepEqual(grouped[2].items.map((x) => x.id), ['r-soon', 'r-later'])
  assert.deepEqual(grouped[3].items.map((x) => x.id), ['g-active'])
  assert.deepEqual(grouped[4].items.map((x) => x.id), ['r-paused'])
})

test('RoutineBox formatRoutineSentence and routineReadStatusCopy produce clean copy for all outcomes', async () => {
  const { formatRoutineSentence, routineReadStatusCopy } = await loadPureExports('RoutineBox.jsx')

  assert.equal(
    formatRoutineSentence({
      starts: '0 9 * * 1-5 (UTC)',
      does: 'Act for you',
      what: 'Check open PRs',
      until: 'release ships',
    }),
    '0 9 * * 1-5 (UTC) - Act for you - Check open PRs - until release ships',
  )

  const ready = routineReadStatusCopy({
    status: 'ready',
    draft: { name: 'Daily triage', does: 'only_tell', starts: 'schedule' },
  })
  assert.equal(ready.tone, 'ok')
  assert.match(ready.title, /Proactive check ready/)

  const needsTime = routineReadStatusCopy({ status: 'needs_more', missing: 'time', draft: {} })
  assert.equal(needsTime.missing, 'time')
  assert.match(needsTime.detail, /when or how often/i)

  const needsEvent = routineReadStatusCopy({ status: 'needs_more', missing: 'event', draft: {} })
  assert.equal(needsEvent.missing, 'event')
  assert.match(needsEvent.detail, /App event/)

  const refused = routineReadStatusCopy({
    status: 'refused',
    detail: 'This Bot does not currently have access to linear.',
    fix: 'connect_app',
  })
  assert.equal(refused.tone, 'danger')
  assert.equal(refused.fix, 'connect_app')

  const notRoutine = routineReadStatusCopy({ status: 'not_routine', detail: "Couldn't read that as a routine." })
  assert.equal(notRoutine.status, 'not_routine')
})

// ---- 2. MemoryView pure helpers ----

test('MemoryView partitionMemoriesByReview enforces the review gate and newest-first order', async () => {
  const { partitionMemoriesByReview } = await loadPureExports('MemoryView.jsx')

  const result = partitionMemoriesByReview([
    { id: 'm1', content: 'Old confirmed', review_state: 'confirmed', updated_at_ms: 100 },
    { id: 'm2', content: 'New confirmed', review_state: 'confirmed', updated_at_ms: 300 },
    { id: 'm3', content: 'Unreviewed bot guess', review_state: 'pending_review', updated_at_ms: 400 },
    { id: 'm4', content: 'Paused preference', review_state: 'paused', updated_at_ms: 200 },
    { id: 'm5', content: 'Declined noise', review_state: 'declined', updated_at_ms: 500 },
  ])

  assert.deepEqual(result.confirmed.map((m) => m.id), ['m2', 'm1'])
  assert.deepEqual(result.paused.map((m) => m.id), ['m4'])
  assert.deepEqual(result.pending.map((m) => m.id), ['m3'])
  assert.deepEqual(result.declined.map((m) => m.id), ['m5'])
  assert.deepEqual(result.activeConfirmedAndPaused.map((m) => m.id), ['m2', 'm1', 'm4'])
  assert.equal(
    result.activeConfirmedAndPaused.some((m) => m.review_state === 'pending_review' || m.review_state === 'declined'),
    false,
  )
})

test('MemoryView filterMemories filters cleanly by Personal vs Bot-scoped, botId, and search query', async () => {
  const { filterMemories } = await loadPureExports('MemoryView.jsx')
  const items = [
    { id: 'p1', scope: 'personal', content: 'Prefers concise Rust code reviews', source_kind: 'user_direct' },
    { id: 'b1', scope: 'bot', bot_id: 'ops', content: 'Production deploy uses blue-green rollout', source_app_id: 'github' },
    { id: 'b2', scope: 'bot', bot_id: 'writer', content: 'Uses spaced hyphens instead of em dashes', source_app_id: 'notion' },
  ]

  assert.deepEqual(filterMemories(items, { scope: 'personal' }).map((m) => m.id), ['p1'])
  assert.deepEqual(filterMemories(items, { scope: 'bot' }).map((m) => m.id), ['b1', 'b2'])
  assert.deepEqual(filterMemories(items, { scope: 'bot', botId: 'ops' }).map((m) => m.id), ['b1'])
  assert.deepEqual(filterMemories(items, { query: 'rust' }).map((m) => m.id), ['p1'])
  assert.deepEqual(filterMemories(items, { query: 'notion' }).map((m) => m.id), ['b2'])
})

// ---- 3. ArtifactPanel pure helpers & security ----

test('ArtifactPanel supports all 6 typed kinds and enforces 400px chat / 320px drawer floors', async () => {
  const {
    ARTIFACT_KINDS,
    MIN_CHAT_WIDTH,
    MIN_DRAWER_WIDTH,
    DEFAULT_DRAWER_WIDTH,
    DRAWER_WIDTH_STORAGE_KEY,
    clampDrawerWidth,
    nextDrawerWidthForKey,
    excelColName,
    isFormulaCell,
  } = await loadPureExports('ArtifactPanel.jsx')

  assert.equal(MIN_CHAT_WIDTH, 400)
  assert.equal(MIN_DRAWER_WIDTH, 320)
  assert.equal(DRAWER_WIDTH_STORAGE_KEY, 'openremote-drawer-width:artifact')
  assert.deepEqual(
    ARTIFACT_KINDS.map((k) => k.id),
    ['document', 'slides', 'dashboard', 'sheet', 'diagram', 'page'],
  )

  // Clamping against 1000px container -> drawer range [320, 600] (keeps 400px for chat).
  assert.equal(clampDrawerWidth(180, 1000), 320)
  assert.equal(clampDrawerWidth(850, 1000), 600)
  assert.equal(clampDrawerWidth(480, 1000), 480)
  assert.equal(clampDrawerWidth(null, 1000), DEFAULT_DRAWER_WIDTH)
  assert.equal(clampDrawerWidth('', 1000), DEFAULT_DRAWER_WIDTH)
  // Narrow viewport (< 720px): floor stays at MIN_DRAWER_WIDTH (320).
  assert.equal(clampDrawerWidth(500, 600), 320)

  // Keyboard resize steps on the right-docked separator.
  assert.equal(nextDrawerWidthForKey('ArrowLeft', 480, 1000), 504)
  assert.equal(nextDrawerWidthForKey('ArrowRight', 480, 1000), 456)
  assert.equal(nextDrawerWidthForKey('Home', 480, 1000), 320)
  assert.equal(nextDrawerWidthForKey('End', 480, 1000), 600)
  assert.equal(nextDrawerWidthForKey('Enter', 480, 1000), null)

  assert.equal(excelColName(0), 'A')
  assert.equal(excelColName(25), 'Z')
  assert.equal(excelColName(26), 'AA')
  assert.equal(isFormulaCell('=SUM(B2:B10)'), true)
  assert.equal(isFormulaCell('Plain text'), false)
})

test('ArtifactPanel page iframe enforces sandbox="allow-scripts" (no allow-same-origin) and CSP connect-src none', async () => {
  const {
    PAGE_SANDBOX_ATTR,
    PAGE_STRICT_CSP,
    isSafePageFrameProps,
    buildSandboxedPageSrcDoc,
    sanitizeSvgSource,
  } = await loadPureExports('ArtifactPanel.jsx')

  assert.equal(PAGE_SANDBOX_ATTR, 'allow-scripts')
  assert.match(PAGE_STRICT_CSP, /connect-src 'none'/)

  const srcDoc = buildSandboxedPageSrcDoc({
    entry: 'index.html',
    files: { 'index.html': '<h1>Interactive tool</h1>' },
  }, 'Tool')
  assert.equal(isSafePageFrameProps({ sandbox: PAGE_SANDBOX_ATTR, srcDoc }), true)
  assert.match(srcDoc, /openremote\.port\.init/)
  assert.match(srcDoc, /capability\.use/)
  assert.match(srcDoc, /capability\.call/)
  assert.match(srcDoc, /capability\.cancel/)

  // Reject unsafe sandbox combinations and missing CSP egress lock.
  assert.equal(isSafePageFrameProps({ sandbox: 'allow-scripts allow-same-origin', srcDoc }), false)
  assert.equal(isSafePageFrameProps({ sandbox: 'allow-scripts allow-top-navigation', srcDoc }), false)
  assert.equal(isSafePageFrameProps({ sandbox: 'allow-same-origin', srcDoc }), false)
  assert.equal(isSafePageFrameProps({ sandbox: 'allow-scripts', srcDoc: '<html><body>no csp</body></html>' }), false)

  // SVG sanitizer strips script tags, foreignObject, and inline event handlers.
  const cleaned = sanitizeSvgSource(
    '<svg onload="alert(1)"><script>evil()</script><rect width="10" height="10" onclick="x()"/><foreignObject><div>bad</div></foreignObject></svg>',
  )
  assert.doesNotMatch(cleaned, /<script|onload|onclick|foreignObject/i)
  assert.match(cleaned, /<rect width="10" height="10"/)
})

// ---- 4. ApprovalCard pure helpers ----

test('ApprovalCard offers 4 scoped decisions normally and 2 human-handoff options when handoff_only is true', async () => {
  const {
    approvalOptionsFor,
    SEMANTIC_ACTION_LABELS,
    semanticActionLabel,
    formatApprovalTarget,
  } = await loadPureExports('ApprovalCard.jsx')

  assert.deepEqual(Object.values(SEMANTIC_ACTION_LABELS), [
    'Payment',
    'Password or security change',
    'Delete or archive',
    'Send to people',
    'Share access',
    'Post or publish',
  ])
  assert.equal(semanticActionLabel('payment'), 'Payment')
  assert.equal(semanticActionLabel('credential_or_security'), 'Password or security change')

  const standard = approvalOptionsFor({ id: 'ap-1', action_kind: 'send_external', handoff_only: false })
  assert.deepEqual(
    standard.map((o) => ({ id: o.id, label: o.label })),
    [
      { id: 'allow_once', label: 'Allow once' },
      { id: 'allow_conversation', label: 'Allow for this chat' },
      { id: 'always_allow', label: 'Always allow' },
      { id: 'deny', label: 'Deny' },
    ],
  )

  const handoff = approvalOptionsFor({ id: 'ap-2', action_kind: 'credential_or_security', handoff_only: true })
  assert.deepEqual(
    handoff.map((o) => ({ id: o.id, label: o.label })),
    [
      { id: 'did_it_myself', label: 'I did it myself' },
      { id: 'deny', label: "Don't do it" },
    ],
  )

  const once = approvalOptionsFor({ id: 'ap-3', action_kind: 'payment', once_only: true })
  assert.deepEqual(once.map((o) => o.id), ['allow_once', 'deny'])

  // Extra Vigilant asks name no action kind, and "always" would hold for this chat only.
  for (const action_kind of [undefined, null]) {
    assert.deepEqual(
      approvalOptionsFor({ id: 'ap-4', action_kind }).map((o) => o.id),
      ['allow_once', 'allow_conversation', 'deny'],
    )
  }

  // The daemon's words name the call, and reach the card as they are.
  const said = 'create_routine: name = "n". Extra Vigilant mode asks before every state-changing action'
  assert.equal(formatApprovalTarget({ tool_name: 'create_routine', summary: said }), said)

  // Never dumps raw JSON verbatim.
  const summarized = formatApprovalTarget({
    action_kind: 'send_external',
    summary: '{"to":"alice@example.com","description":"Send Q4 summary"}',
  })
  assert.equal(summarized.startsWith('{'), false)
  assert.match(summarized, /alice@example\.com/)
})

test('Carry on is offered only for a call that has not run and that the daemon says nothing of', async () => {
  const { afterApprovalDecision } = await loadPureExports('ApprovalCard.jsx')
  const after = (status, decision, tells_chat) => afterApprovalDecision({ status, tells_chat }, decision)
  assert.deepEqual(after('allowed', 'allow_once', false), { carryOn: true, note: null })
  assert.deepEqual(after('allowed', 'allow_once', true), { carryOn: false, note: null })
  assert.deepEqual(after('denied', 'deny', false), { carryOn: false, note: null })
  for (const decision of ['allow_once', 'deny']) {
    assert.deepEqual(after('used', decision, false), { carryOn: false, note: 'This call had already run.' })
  }
})

// ---- 5. Wiring, styling, naming, and em-dash invariants ----

test('all 4 new Bot surface components use PickerMenu (zero <select>) and say App (never harness)', () => {
  for (const file of NEW_JSX_FILES) {
    const text = source(file)
    assert.doesNotMatch(text, /<select\b/, `${file} must not render native <select>`)
    assert.doesNotMatch(text, /\bharness(?:es)?\b/i, `${file} must say App instead of harness`)
  }
  assert.match(source('RoutineBox.jsx'), /import PickerMenu from '\.\/PickerMenu\.jsx'/)
  assert.match(source('MemoryView.jsx'), /import PickerMenu from '\.\/PickerMenu\.jsx'/)
  assert.match(source('ArtifactPanel.jsx'), /import PickerMenu from '\.\/PickerMenu\.jsx'/)
})

test('BotSurfaces.css uses dark tokens, zero box-shadow, and dual reduced-motion gating', () => {
  const css = source('BotSurfaces.css')
  for (const token of ['--bg-app', '--bg-side', '--fg', '--muted', '--accent', '--border', '--focus-ring', '--font-mono']) {
    assert.ok(css.includes(token), `BotSurfaces.css must reference ${token}`)
  }
  assert.doesNotMatch(css, /box-shadow/, 'BotSurfaces.css must stay flat with zero box-shadow')
  assert.match(css, /@media \(prefers-reduced-motion: reduce\)/)
  assert.match(css, /html\[data-reduce-motion\]/)
  assert.match(css, /@media \(prefers-reduced-motion: no-preference\)/)
  assert.match(css, /html:not\(\[data-reduce-motion\]\)/)
})

test('zero em dashes (U+2014) exist in any owned Bot surface file', () => {
  for (const file of OWNED_FILES) {
    assert.equal(source(file).includes('\u2014'), false, `${file} contains a forbidden em dash (U+2014)`)
  }
})

test('existing views cleanly integrate RoutineBox, MemoryView, ArtifactPanel, ApprovalCard, and Group chat routing', () => {
  const automations = source('AutomationsView.jsx')
  assert.match(automations, /import RoutineBox from '\.\/RoutineBox\.jsx'/)
  assert.match(automations, /id: 'routines', label: 'Bot Routines'/)
  assert.match(automations, /<RoutineBox onOpenChat=\{onOpenChat\} \/>/)
  // A run started here is in no list yet, so it is opened by its bot, inside Bots.
  assert.match(source('RoutineBox.jsx'), /onOpenChat\?\.\(row\.bot_id \? botsView\(row\.bot_id, res\.session_id\)/)

  const app = source('App.jsx')
  assert.match(app, /import MemoryView from '\.\/MemoryView\.jsx'/)
  assert.match(app, /import ArtifactPanel from '\.\/ArtifactPanel\.jsx'/)
  assert.match(app, /'memory'/)
  assert.match(app, /'artifacts'/)
  assert.match(app, /<MemoryView \/>/)
  assert.match(app, /<ArtifactPanel standalone \/>/)
  // A group is talked to inside Bots, which hands its members to the new chat.
  assert.match(source('BotsView.jsx'), /participantBotIds: crew\.members/)

  const newChat = source('NewChat.jsx')
  assert.match(newChat, /\/sessions\/route/)
  assert.match(newChat, /participantBotIds/)
  assert.match(newChat, /Group:/)

  const chatView = source('ChatView.jsx')
  assert.match(chatView, /import ApprovalCard, \{ ConversationAllowancesBar, afterApprovalDecision \} from '\.\/ApprovalCard\.jsx'/)
  assert.match(chatView, /import ArtifactPanel from '\.\/ArtifactPanel\.jsx'/)
  assert.match(chatView, /\/sessions\/\$\{encodeURIComponent\(chat\.id\)\}\/bot/)
  assert.match(chatView, /\/sessions\/\$\{encodeURIComponent\(chat\.id\)\}\/carry-on/)
  assert.match(chatView, /<ConversationAllowancesBar/)
  assert.match(chatView, /<ApprovalCard/)
  assert.match(chatView, /<ArtifactPanel/)
  assert.match(chatView, /bot-answer:/)

  const artifactPanel = source('ArtifactPanel.jsx')
  assert.match(artifactPanel, /role="separator"/)
  assert.match(artifactPanel, /sandbox=\{PAGE_SANDBOX_ATTR\}/)
  assert.match(artifactPanel, /new MessageChannel\(\)/)
  assert.match(artifactPanel, /\/comment-threads/)
  assert.match(artifactPanel, /\/versions\/\$\{encodeURIComponent\(versionNum\)\}\/restore/)
  assert.match(artifactPanel, /\/export\?format=/)
})

test('on the phone, the scope filter and the small buttons are 44 px targets like the rest of the phone', () => {
  const css = source('BotSurfaces.css')
  assert.match(css, /\.is-mobile :is\(\.bs-seg-btn, \.bs-btn--sm\) \{\s*min-height: 44px;/)
})
