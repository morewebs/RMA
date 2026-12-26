import assert from 'node:assert/strict'
import test from 'node:test'

import {
  RULE_FALLBACK,
  RULE_GONE,
  RULE_STARTED,
  RULES_SECTION,
  registerRuleRun,
  ruleAnswer,
  ruleBlockedRowLine,
  ruleCannotRun,
  ruleCannotRunTitle,
  ruleControl,
  ruleMachineLabel,
  ruleMachineState,
  ruleOfChat,
  ruleRequest,
  ruleRunAvailable,
  ruleRunRows,
  ruleWaitingChat,
  runRule,
  runningLine,
  subscribeRuleRun,
  waitingChat,
} from './rule-run.js'

// The daemon's machine list, one row per machine, as the console holds it.
const machines = [
  { machine: { id: 'box', name: 'build-box', status: 'online', this_machine: false } },
  { machine: { id: 'mini', name: 'mac-mini', status: 'waiting', this_machine: false } },
  { machine: { id: 'here', name: 'laptop', status: 'online', this_machine: true } },
]

const rule = (id, extra = {}) => ({
  id,
  name: `rule ${id}`,
  enabled: true,
  machine: null,
  trigger: { kind: 'daily', time: '09:00' },
  ...extra,
})

test('a rule is offered when it is on and the machine it names is online', () => {
  assert.equal(ruleCannotRun(rule('a'), machines), null)
  assert.equal(
    ruleCannotRun(rule('a', { machine: 'box' }), machines),
    null,
    'a rule on a machine that is online can run',
  )
  assert.equal(ruleCannotRun(rule('a', { machine: 'here' }), machines), null, 'this computer counts too')
  assert.equal(RULES_SECTION, 'Rules')
})

test('a rule that cannot run is not offered, and says which way it is stuck', () => {
  assert.equal(ruleCannotRun(rule('a', { enabled: false }), machines), 'paused')
  assert.equal(ruleCannotRun(rule('a', { machine: 'gone' }), machines), 'no-machine')
  assert.equal(ruleCannotRun(rule('a', { machine: 'mini' }), machines), 'machine-offline')
  assert.equal(
    ruleCannotRun(rule('a', { machine: 'box' }), [], { answered: false }),
    'not-answered',
    'unknown is not a yes: a machine list that has not answered offers nothing',
  )
  assert.equal(ruleCannotRun(rule('a', { name: '  ' }), machines), 'nameless')
  assert.equal(ruleCannotRun(null, machines), 'missing')
})

test('the rows keep the Automations list order and name when and where', () => {
  const rows = ruleRunRows(
    [
      rule('nightly', { name: 'Nightly review' }),
      rule('paused', { name: 'Paused one', enabled: false }),
      rule('build', { name: 'Build check', machine: 'box', trigger: { kind: 'webhook', key: 'k' } }),
      rule('waiting', { name: 'Waiting one', machine: 'mini' }),
      rule('gone', { name: 'Gone one', machine: 'nope' }),
    ],
    machines,
  )
  assert.deepEqual(rows.map((r) => r.id), ['nightly', 'build'], 'only the runnable ones, in list order')
  assert.deepEqual(rows[0], {
    id: 'nightly',
    name: 'Nightly review',
    sub: 'Every day at 09:00 · this computer',
  })
  assert.equal(rows[1].sub, 'A webhook arrives · build-box', 'a machine rule names its machine')
  assert.equal(ruleMachineLabel(rule('x', { machine: 'box' }), machines), 'build-box')
  assert.equal(ruleMachineLabel(rule('x'), machines), 'this computer')
  assert.equal(ruleMachineLabel(rule('x', { machine: 'gone' }), machines), 'a machine')
  assert.deepEqual(ruleRunRows(undefined, machines), [], 'a list that has not arrived offers nothing')
})

test('the answer is one line, and each phase has its own', () => {
  assert.equal(runningLine('Nightly review'), 'Running “Nightly review”.')
  assert.equal(ruleAnswer({ phase: 'running', name: 'Nightly review' }), 'Running “Nightly review”.')
  assert.equal(ruleAnswer({ phase: 'started' }), RULE_STARTED)
  assert.equal(ruleAnswer({ phase: 'refused', error: 'build-box is offline' }), 'build-box is offline')
  assert.equal(ruleAnswer({ phase: 'refused', error: null }), RULE_FALLBACK)
  assert.equal(ruleAnswer({}), 'Running “that rule”.', 'a name-less run still reads as a sentence')
})

test('the seam answers a request with the shape the palette renders', async () => {
  assert.equal(ruleRunAvailable(), false, 'nothing registered: no rules are offered')
  const ran = []
  const unregister = registerRuleRun(async (id) => {
    ran.push(id)
    return id === 'works' ? { ok: true } : { ok: false, error: 'The daemon refused: no machine is on.' }
  })
  assert.equal(ruleRunAvailable(), true)
  assert.deepEqual(await runRule('works'), { ok: true })
  assert.deepEqual(ran, ['works'])
  assert.deepEqual(await runRule('refused'), {
    ok: false,
    error: 'The daemon refused: no machine is on.',
  })
  unregister()
  assert.equal(ruleRunAvailable(), false)
  assert.deepEqual(await runRule('works'), { ok: false, error: RULE_GONE }, 'no view, no run')
})

test('a handler that throws and a result with no sentence both become refusals', async () => {
  const unregister = registerRuleRun(() => {
    throw new Error('the daemon did not answer in time')
  })
  assert.deepEqual(await runRule('x'), { ok: false, error: 'the daemon did not answer in time' })
  unregister()
  const unregisterSilent = registerRuleRun(async () => ({ ok: false }))
  assert.deepEqual(await runRule('x'), { ok: false, error: RULE_FALLBACK })
  unregisterSilent()
})

test('the group follows the seam coming and going, and only clears its own', () => {
  const seen = []
  const stop = subscribeRuleRun(() => seen.push(ruleRunAvailable()))
  const first = registerRuleRun(async () => ({ ok: true }))
  assert.deepEqual(seen, [true], 'the palette hears about the action arriving')
  const second = registerRuleRun(async () => ({ ok: true }))
  assert.equal(ruleRunAvailable(), true)
  first()
  assert.equal(ruleRunAvailable(), true, 'the first view leaving does not take the second one away')
  second()
  assert.deepEqual(seen, [true, true, false])
  stop()
  registerRuleRun(async () => ({ ok: true }))()
  assert.deepEqual(seen, [true, true, false], 'an unsubscribed listener hears nothing')
})

test('the newest view leaving puts the one behind it back, not an empty seam', async () => {
  // Two panes can both show Automations: the newest answers, and when it
  // unmounts the one still on screen has to answer again. Before the stack this
  // was the order that emptied the seam while a view was mounted.
  const first = registerRuleRun(async () => ({ ok: true }))
  const second = registerRuleRun(async () => ({ ok: false, error: 'the second pane said no' }))
  assert.deepEqual(await runRule('rule-1'), { ok: false, error: 'the second pane said no' })
  second()
  assert.equal(ruleRunAvailable(), true, 'a view is still on screen')
  assert.deepEqual(await runRule('rule-1'), { ok: true }, 'and it is the one that answers')
  // Unregistering twice is the same as unregistering once.
  second()
  assert.equal(ruleRunAvailable(), true)
  first()
  assert.equal(ruleRunAvailable(), false, 'the last one leaving closes the seam')
  assert.deepEqual(await runRule('rule-1'), { ok: false, error: RULE_GONE })
})

test('a rule says where its machine stands, never by id', () => {
  // A saved machine that left the account names a sentence, not an id: an id is
  // the one thing a person cannot use.
  assert.deepEqual(ruleMachineState(rule('a'), machines), { state: 'here', label: 'this computer' })
  assert.equal(ruleMachineState(rule('a', { machine: 'box' }), machines).state, 'online')
  assert.equal(ruleMachineState(rule('a', { machine: 'box' }), machines).label, 'build-box')
  assert.equal(ruleMachineState(rule('a', { machine: 'mini' }), machines).state, 'offline')
  const gone = ruleMachineState(rule('a', { machine: 'gone' }), machines)
  assert.equal(gone.state, 'gone')
  assert.equal(gone.label, 'a machine that is no longer in your account')
  assert.equal(gone.label.includes('gone'), false, 'the id is not what a person reads')
})

test('the Run button says why it is off, in the row own words', () => {
  assert.equal(ruleCannotRunTitle(null), 'Run now')
  assert.equal(ruleCannotRunTitle('paused'), 'Enable the rule to run it')
  assert.equal(ruleCannotRunTitle('machine-offline'), 'Its machine has not come online yet')
  assert.match(ruleCannotRunTitle('no-machine'), /no longer in your account/)
  assert.match(ruleCannotRunTitle('not-answered'), /has not answered/)
  // The title comes from the same code the palette refuses on, so the two
  // surfaces cannot disagree: every code the predicate returns has words.
  for (const code of ['paused', 'no-machine', 'machine-offline', 'not-answered', 'nameless', 'missing']) {
    assert.notEqual(ruleCannotRunTitle(code), 'Run now', code)
  }
})

test('the rule row says why a rule cannot run, in a short line of its own words', () => {
  // A tooltip is not a visible sentence: a row whose machine is asleep used to
  // look exactly like a healthy one. The row now carries the fact, as a
  // fragment so it fits beside the when, the harness and the last run.
  assert.equal(ruleBlockedRowLine('machine-offline'), 'its machine is offline')
  assert.equal(ruleBlockedRowLine('no-machine'), 'its machine is gone')
  assert.equal(ruleBlockedRowLine('not-answered'), 'still reading its machine')
  // Paused has the row's own off class; missing and nameless are not about a
  // machine and never reach a drawn row; a rule that runs says nothing extra.
  for (const code of ['paused', 'missing', 'nameless', null, undefined, '']) {
    assert.equal(ruleBlockedRowLine(code), null, String(code))
  }
  const rule = {
    id: 'r1',
    name: 'Nightly sweep',
    enabled: true,
    harness: 'claude',
    machine: 'm1',
    trigger: { kind: 'clock' },
  }
  const machines = [{ machine: { id: 'm1', name: 'studio', status: 'online' } }]
  assert.equal(ruleCannotRun(rule, machines), null)
  assert.equal(ruleBlockedRowLine(ruleCannotRun(rule, machines)), null)
})

test('a row and its tooltip read one table, so they cannot disagree', () => {
  // The machine-caused codes keep the tooltip sentences they had; the row
  // sentence is the same fact in fewer words, and both come from one place.
  const pairs = [
    ['machine-offline', 'Its machine has not come online yet'],
    ['no-machine', 'The machine this rule ran on is no longer in your account'],
    ['not-answered', 'The list of machines has not answered yet'],
  ]
  for (const [code, title] of pairs) {
    assert.equal(ruleCannotRunTitle(code), title, code)
    assert.ok(ruleBlockedRowLine(code), code)
  }
})
test('a rule offers Stop only while the chat it started is in flight', () => {
  const chats = {
    live: { id: 'live', status: 'running', title: 'Fix the parser' },
    work: { id: 'work', status: 'working', title: 'A daemon word' },
    wait: { id: 'wait', status: 'waiting', title: 'Waiting on an answer' },
    idle: { id: 'idle', status: 'idle', title: 'Idle chat' },
    stop: { id: 'stop', status: 'stopped', title: 'Stopped chat' },
    start: { id: 'start', status: 'starting', title: 'Starting chat' },
  }
  // No last chat: the rule has not started one from this console.
  assert.equal(ruleControl(rule('a'), { chats }), 'run')
  // The chat it names is gone from the list: nothing to stop.
  assert.equal(ruleControl(rule('a', { last_chat: 'gone' }), { chats }), 'run')
  // Not in flight: idle and stopped both offer Run.
  assert.equal(ruleControl(rule('a', { last_chat: 'idle' }), { chats }), 'run')
  assert.equal(ruleControl(rule('a', { last_chat: 'stop' }), { chats }), 'run')
  // working, in either vocabulary, is the state a stop can end.
  assert.equal(ruleControl(rule('a', { last_chat: 'live' }), { chats }), 'stop')
  assert.equal(ruleControl(rule('a', { last_chat: 'work' }), { chats }), 'stop')
  // waiting too: the stop lane counts it, because a process and a meter are
  // both live while the harness holds a question.
  assert.equal(ruleControl(rule('a', { last_chat: 'wait' }), { chats }), 'stop')
  // starting has not taken its first turn, which is where the stop lane's
  // scope ends.
  assert.equal(ruleControl(rule('a', { last_chat: 'start' }), { chats }), 'run')
  // The poll answers when the live record has not arrived, and the other way.
  assert.equal(ruleControl(rule('a', { last_chat: 's1' }), { sessions: [{ id: 's1', status: 'working' }] }), 'stop')
  assert.equal(ruleControl(rule('a', { last_chat: 's1' }), { chats: {}, sessions: [] }), 'run')
})

test('a run waits while its chat, or a worker of it, asks for something', () => {
  const run = { id: 'r1', chat: 's1', status: 'running' }
  const worker = (status) => ({ id: 's2', status, parent: { chat: 's1', spawned_at: 1 } })
  assert.equal(waitingChat(run, { sessions: [{ id: 's1', status: 'waiting' }] }), 's1')
  assert.equal(waitingChat(run, { sessions: [{ id: 's1', status: 'working' }] }), null)
  assert.equal(waitingChat(run, { sessions: [{ id: 's1', status: 'working' }, worker('waiting')] }), 's2')
  // The live chat knows before the next poll does, in both directions.
  assert.equal(waitingChat(run, { chats: { s1: { status: 'waiting' } }, sessions: [{ id: 's1', status: 'working' }] }), 's1')
  assert.equal(waitingChat(run, { chats: { s1: { status: 'running' } }, sessions: [{ id: 's1', status: 'waiting' }] }), null)
  // A finished run waits for nobody, whatever its chat did next.
  assert.equal(waitingChat({ ...run, status: 'completed' }, { sessions: [{ id: 's1', status: 'waiting' }] }), null)
  assert.equal(waitingChat({ status: 'running' }, { sessions: [] }), null, 'a private chat on another computer')
  assert.equal(waitingChat(null), null)
})

test('a rule waits with the chat of its last run', () => {
  const sessions = [{ id: 's1', status: 'waiting' }]
  assert.equal(ruleWaitingChat(rule('a', { last_chat: 's1' }), { sessions }), 's1')
  assert.equal(ruleWaitingChat(rule('a', { runs: [{ id: 'r1', chat: 's1', status: 'running' }] }), { sessions }), 's1')
  assert.equal(ruleWaitingChat(rule('a'), { sessions }), null)
})

test('a chat finds the rule that started it', () => {
  const rules = [rule('a', { last_chat: 'new', runs: [{ id: 'r1', chat: 'old', status: 'completed' }] }), rule('b')]
  const sessions = [{ id: 's1', rule_id: 'b' }, { id: 's2', rule_id: 'removed' }, { id: 'old' }, { id: 'own' }]
  assert.equal(ruleOfChat('s1', { rules, sessions }).id, 'b')
  assert.equal(ruleOfChat('s2', { rules, sessions }), null, 'its rule was removed')
  // Chats from before they named their rule are found among its runs.
  assert.equal(ruleOfChat('old', { rules, sessions }).id, 'a')
  assert.equal(ruleOfChat('new', { rules, sessions }).id, 'a')
  assert.equal(ruleOfChat('own', { rules, sessions }), null)
  assert.equal(ruleOfChat('s1', { rules: null, sessions }), null)
})

test('a request to show a rule waits for the page, once', () => {
  ruleRequest.send('a')
  assert.equal(ruleRequest.take(), 'a')
  assert.equal(ruleRequest.take(), null)
  const seen = []
  const undo = ruleRequest.follow((id) => seen.push(id))
  ruleRequest.send('b')
  undo()
  assert.deepEqual(seen, ['b'])
  assert.equal(ruleRequest.take(), null)
})
