import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { activitySummary, deniedAnswer, groupsAtWork, quietRail, railActivity, reasoningLabel, toolApprovals, toolHint, workIsLive, workLabel, workRail, workStep } from './quiet-rail.js'

const prompt = { kind: 'message', id: 'prompt', role: 'user' }
const activeStep = { kind: 'tool', id: 'step', name: 'Read', result: null }
const currentActivity = (status, items, options) => railActivity(quietRail(items), status, options)

test('parallel subagents keep separate steps without taking over the chat live line', () => {
  const spawn = id => ({ kind: 'tool', id, callId: id, name: 'spawn_agent', result: '', input: { agentPath: '/root/' + id } })
  const child = id => ({ ...activeStep, id: 'read-' + id, parentCallId: id })
  const rail = workRail([prompt, spawn('a'), spawn('b'), child('b'), child('a')])
  assert.deepEqual(rail.slice(1).map(group => group.items.map(item => item.id)), [['a', 'read-a'], ['b', 'read-b']])
  assert.equal(railActivity(rail, 'working').label, 'Thinking')
  assert.equal(workStep(rail[1].items[0]).hint, '/root/a')
  assert.equal(workRail([child('missing')])[0].items[0].id, 'read-missing')
})

test('quiet active turns distinguish App startup from waiting on its response', () => {
  assert.deepEqual(currentActivity('starting', []), { label: 'Starting the App', waitKey: 'starting' })
  const first = currentActivity('working', [prompt])
  assert.deepEqual(first, { label: 'Thinking', waitKey: 'reply-prompt' })
  // Between steps the turn's last group stays the live line.
  assert.deepEqual(currentActivity('running', [prompt, { ...activeStep, result: 'done' }]), { workId: 'work-step' })
  assert.deepEqual(currentActivity('working', [prompt, { ...prompt, id: 'prompt-2' }]), {
    label: 'Thinking', waitKey: 'reply-prompt-2',
  })
})

test('thinking keeps a quiet row and a separate wait line until the next step', () => {
  assert.deepEqual(currentActivity('running', [activeStep, prompt]), currentActivity('running', [prompt]))
  const thinking = { kind: 'reasoning-stream', id: 'thinking' }
  const preamble = { kind: 'message', id: 'preamble', role: 'agent' }
  assert.deepEqual(currentActivity('running', [prompt, thinking]), {
    ...currentActivity('running', [prompt]), reasoningId: 'thinking',
  })
  assert.equal(currentActivity('running', [prompt, thinking, { ...activeStep, result: 'done' }])?.reasoningId, undefined)
  assert.deepEqual(currentActivity('running', [prompt, thinking, preamble, activeStep]), { workId: 'work-step' })
})

test('a reply that does not end the turn is followed by a line after a while', () => {
  const said = { kind: 'message', id: 'said', role: 'agent' }
  const after = { label: 'Still working', waitKey: 'after-said', later: true }
  assert.deepEqual(currentActivity('working', [prompt, activeStep, said]), after)
  assert.deepEqual(currentActivity('working', [prompt, said]), after)
  assert.equal(currentActivity('idle', [prompt, said]), null)
})

test('steps without a result still run while their turn goes on, also behind a reply', () => {
  const said = { kind: 'message', id: 'said', role: 'agent' }
  const rail = quietRail([{ ...activeStep, id: 'old' }, prompt, activeStep, said])
  assert.deepEqual([...groupsAtWork(rail, 'working')], ['work-step'], 'not the ones of an earlier turn')
  assert.equal(groupsAtWork(rail, 'idle').size, 0)
  assert.equal(groupsAtWork(rail, 'working', { reachable: false }).size, 0)
})

test('a reply being written, a decision, or an inactive or unreachable chat needs no wait line', () => {
  const stream = { kind: 'stream', id: 'reply' }
  assert.equal(currentActivity('working', [prompt, stream, activeStep]), null)
  const settled = { kind: 'message', id: 'settled', role: 'agent' }
  assert.ok(currentActivity('working', [settled, prompt])?.label, 'the next prompt gets a wait line')
  assert.equal(currentActivity('working', [prompt, activeStep, { kind: 'decision', pending: true }]), null)
  for (const status of ['waiting', 'idle', 'stopped', 'failed']) {
    assert.equal(currentActivity(status, [prompt, activeStep]), null, status)
  }
  assert.equal(currentActivity('working', [prompt], { reachable: false }), null)
})

test('the working ring moves only when both motion preferences allow it', () => {
  const css = readFileSync(new URL('./chatview.css', import.meta.url), 'utf8')
  assert.match(css, /@media \(prefers-reduced-motion: no-preference\) and \(forced-colors: none\) \{\s*html:not\(\[data-reduce-motion\]\) \.cv-ring circle\s*\{[^}]*animation: cv-ring/)
})

test('thinking has its own row while consecutive tools stay grouped', () => {
  const rail = quietRail([
    { kind: 'message', id: 'u', role: 'user', text: 'who are you' },
    { kind: 'reasoning', id: 'r', text: 'long thought' },
    { kind: 'tool', id: 't1', name: 'skill', input: { id: 'opencode' }, result: 'huge' },
    { kind: 'tool', id: 't2', name: 'webfetch', input: { url: 'https://opencode.ai/v2/llms.txt' }, result: 'page' },
    { kind: 'message', id: 'a', role: 'assistant', text: 'I am Grok.' },
  ])
  assert.equal(rail.length, 4)
  assert.equal(rail[1].kind, 'reasoning')
  assert.equal(rail[2].kind, 'work')
  assert.equal(rail[2].items.length, 2)
  assert.equal(workLabel(rail[2].items, false), 'skill, webfetch')
  assert.equal(toolHint(rail[2].items[1]), 'opencode.ai/v2/llms.txt')
})

test('thinking copy only shows tokens and elapsed time when the App reported enough to know', () => {
  assert.equal(reasoningLabel({ live: true, tokens: 33 }), 'Thinking... \u00b7 33 tokens')
  assert.equal(reasoningLabel({ live: true, tokens: 1 }), 'Thinking... \u00b7 1 token')
  assert.equal(reasoningLabel({ live: true }), 'Thinking...')
  assert.deepEqual([555, 1000, 2100, 3100].map(durationMs => reasoningLabel({ durationMs })), [
    'Thought for 0s', 'Thought for 1s', 'Thought for 2s', 'Thought for 3s',
  ])
  assert.equal(reasoningLabel({ durationMs: 65900 }), 'Thought for 1m 5s')
  assert.equal(reasoningLabel({ durationMs: null, tokens: 5 }), 'Thought')
})

test('a question that is still waiting stays in the thread', () => {
  const rail = quietRail([
    { kind: 'tool', id: 't', name: 'bash', result: null },
    { kind: 'decision', id: 'd', pending: true },
  ])
  assert.equal(rail[0].kind, 'work')
  assert.equal(rail[1].kind, 'decision')
})

test('a live step names the tool that is running', () => {
  assert.equal(
    workLabel([{ kind: 'tool', name: 'webfetch', result: null }], true),
    'webfetch',
  )
})

test('an opened step: a browser step in words with its output, a page read folded', async () => {
  const { workStep } = await import('./quiet-rail.js')
  const click = workStep({ kind: 'tool', id: 'b1', name: 'mcp__openremote__browser_click', input: { element: 'Sign in', url: 'https://a.test/' }, result: 'clicked' })
  assert.equal(click.label, 'Browser · click')
  assert.equal(click.hint, null, 'the facts replace the hint')
  assert.equal(click.browser.description, 'Sign in')
  assert.equal(click.out, 'clicked')
  assert.equal(click.fold, false)
  const read = workStep({ kind: 'tool', id: 'b2', name: 'mcp__openremote__browser_snapshot', input: {}, result: 'a long page' })
  assert.equal(read.label, 'Browser · read page')
  assert.equal(read.fold, true, 'a page read as text folds')
  const team = workStep({ kind: 'tool', id: 't', name: 'agents_start', input: { brief: 'x' }, result: '{"chat":"c1"}' })
  assert.equal(team.browser, null)
  assert.equal(team.out, '{"chat":"c1"}', 'a team tool answers in the same Out row')
  assert.equal(team.fold, false)
  const plain = workStep({ kind: 'tool', id: 'w', name: 'webfetch', input: { url: 'https://docs.rs/serde' }, result: null })
  assert.equal(plain.hint, 'docs.rs/serde')
  assert.equal(plain.out, null)
})

const run = (id, command, result = 'out') => ({ kind: 'tool', id, name: 'commandExecution', input: { command }, result })

test('a Codex command reads as the command it ran, never as the protocol item', () => {
  assert.equal(workLabel([run('a', 'ls')], false), 'Ran a command')
  assert.equal(workLabel([run('a', 'ls'), run('b', 'pwd'), run('c', 'id')], false), 'Ran 3 commands')
  // Counted with the other tools of the row, not in place of them.
  const mixed = [run('a', 'ls'), run('b', 'pwd'), { kind: 'tool', id: 'w', name: 'WebSearch', input: { query: 'x' }, result: 'r' }]
  assert.equal(workLabel(mixed, false), 'Ran 2 commands, WebSearch')
  for (const label of [workLabel(mixed, false), workStep(mixed[0]).label]) assert.ok(!label.includes('commandExecution'))
})

test('a running command names what it is running, without its shell wrapper', () => {
  const running = { kind: 'tool', id: 'a', name: 'commandExecution', input: { command: "powershell.exe -Command 'rg -n x src'" }, result: null }
  assert.equal(workLabel([running], true), 'Running rg -n x src')
  assert.equal(workLabel([{ ...running, input: {} }], true), 'Running a command')
  // Another harness's own tool name is its own word and stays.
  assert.equal(workLabel([{ kind: 'tool', id: 'b', name: 'Bash', input: { command: 'ls' }, result: null }], true), 'Bash')
})

test('an opened command step shows the command that ran', () => {
  const step = workStep(run('a', '/bin/bash -lc "git status --short"'))
  assert.equal(step.label, 'Ran')
  assert.equal(step.hint, 'git status --short')
  assert.equal(toolHint(run('a', 'npm test')), 'npm test')
})

test('garbled characters in a command\'s output are repaired, and the received text is kept', () => {
  const garbled = new TextDecoder('windows-1252').decode(Buffer.from('it\u2019s done \u2705', 'utf8'))
  const step = workStep(run('a', 'Get-Content notes.md', garbled))
  assert.equal(step.out, 'it\u2019s done \u2705')
  assert.equal(step.repaired, true)
  assert.equal(step.received, garbled)
  // Clean output is untouched, and a tool that is not a command is not read.
  assert.equal(workStep(run('a', 'ls', 'plain')).repaired, false)
  assert.equal(workStep({ kind: 'tool', id: 'f', name: 'Read', input: { file_path: 'a.md' }, result: garbled }).out, garbled)
})

test('settled turns keep the reply prominent and put interleaved commands and updates behind one activity row', () => {
  const update = { kind: 'message', id: 'update', role: 'agent', text: 'I will check the logs.' }
  const thought = { kind: 'reasoning', id: 'thought', text: 'internal thought' }
  const command = run('test', 'npm test', 'raw terminal output')
  const reply = { ...update, id: 'reply', text: 'CI is green.' }
  const next = { ...prompt, id: 'next' }
  const items = [prompt, update, thought, command, reply, next]
  const rail = quietRail(items, { status: 'running' })
  assert.deepEqual(rail.map(item => item.kind), ['message', 'activity', 'message', 'message'])
  assert.deepEqual(rail[1].items, quietRail([update, thought, command]))
  assert.equal(rail[2], reply)
  assert.deepEqual(items, [prompt, update, thought, command, reply, next])
})

test('live updates, decisions, daemon notes, and assistant text in interrupted turns remain visible', () => {
  const update = { kind: 'message', id: 'update', role: 'agent', text: 'The service returned a partial result.' }
  const decision = { kind: 'decision', id: 'approve', pending: true }
  const note = { kind: 'message', id: 'note', role: 'note' }
  assert.deepEqual(quietRail([prompt, update, activeStep, decision], { status: 'waiting' }).map(i => i.kind),
    ['message', 'message', 'work', 'decision'])
  assert.deepEqual(quietRail([prompt, update, note, activeStep], { status: 'failed' }).map(i => i.id),
    ['prompt', 'update', 'note', 'work-step'])
  const completedDecision = { ...decision, pending: false }
  assert.ok(quietRail([prompt, activeStep, completedDecision, update], { status: 'idle' }).includes(completedDecision))
  assert.equal(quietRail([prompt, update, activeStep], { status: 'failed' })[1], update)
})

test('the line a turn leaves at its end keeps its place after the turn\'s work', () => {
  const step = { ...activeStep, id: 'read', result: 'done' }
  const partial = { kind: 'message', id: 'partial', role: 'agent', text: 'Half a sen' }
  const end = { kind: 'message', id: 'turn-end-9', role: 'note', turnEnd: 'interrupted', text: 'Interrupted' }
  const next = { ...prompt, id: 'next' }
  const items = [prompt, step, partial, end, next]
  assert.deepEqual(workRail(items).map((item) => item.id), ['prompt', 'work-read', 'partial', 'turn-end-9', 'next'])
  assert.equal(workRail(items)[3], end)
  assert.deepEqual(quietRail(items, { status: 'idle' }).map((item) => item.id),
    ['prompt', 'activity-read', 'partial', 'turn-end-9', 'next'])
})

// ---- a call and the approval it waits for ----

const call = (id, name, input, over = {}) => ({ kind: 'tool', id, name, turn: 1, callId: null, input, result: null, state: 'ok', ...over })
const approval = (id, over = {}) => ({
  kind: 'decision', decisionKind: 'approval', id, turn: 1, toolName: 'Bash', input: { command: 'git push' },
  request: { tool_name: 'Bash', input: { command: 'git push' } },
  options: [{ id: 'allow', label: 'Allow' }, { id: 'deny', label: 'Deny' }],
  pending: true, state: 'pending', answeredChoice: null, ...over,
})
const answered = (id, choice, over = {}) => approval(id, { pending: false, state: 'answered', answeredChoice: choice, ...over })

test('a call is waiting while its approval is pending, and denied once it is refused', () => {
  const push = call('push', 'Bash', { command: 'git push' })
  assert.deepEqual([...toolApprovals([prompt, push, approval('d1')])], [['push', 'waiting']])
  assert.deepEqual([...toolApprovals([prompt, { ...push, result: 'Denied', state: 'failed' }, answered('d1', 'deny')])], [['push', 'denied']])
  // Allowed, it is an ordinary call again; so is one whose request the App withdrew.
  assert.equal(toolApprovals([prompt, push, answered('d1', 'allow')]).size, 0)
  assert.equal(toolApprovals([prompt, push, approval('d1', { pending: false, state: 'retired' })]).size, 0)
  // The work row carries the state on the call, where the sentence reads it.
  const rail = workRail([prompt, push, approval('d1')])
  assert.equal(rail[1].items[0].approval, 'waiting')
  assert.equal(push.approval, undefined, 'the stored item is not changed')
  assert.equal(quietRail([prompt, push, approval('d1')], { status: 'waiting' })[1].items[0].approval, 'waiting')
  // Nothing to pair: the same items come back.
  const plain = [prompt, { ...push, result: 'ok' }]
  assert.equal(workRail(plain)[1].items[0], plain[1])
})

test('an approval finds its own call: by the call id, then the same input, then the nearest of its name', () => {
  // Two calls of one tool at once, the request naming the second by id.
  const a = call('a', 'Bash', { command: 'ls' }, { callId: 'call-a' })
  const b = call('b', 'Bash', { command: 'rm -rf build' }, { callId: 'call-b' })
  const byId = approval('d1', { input: null, request: { tool_use_id: 'call-b' } })
  assert.deepEqual([...toolApprovals([a, b, byId])], [['b', 'waiting']])
  // Codex names the item, OpenCode the call.
  assert.deepEqual([...toolApprovals([a, b, approval('d1', { toolName: 'commandExecution', input: null, request: { itemId: 'call-a' } })])], [['a', 'waiting']])
  assert.deepEqual([...toolApprovals([a, b, approval('d1', { toolName: 'bash', input: null, request: { tool: { callID: 'call-b' } } })])], [['b', 'waiting']])
  // No id: the call with the same input.
  assert.deepEqual([...toolApprovals([a, b, approval('d1', { input: { command: 'rm -rf build' }, request: {} })])], [['b', 'waiting']])
  // Neither: the nearest unanswered call of that name, and each approval takes its own.
  const first = answered('d1', 'decline', { toolName: 'commandExecution', input: null, request: {} })
  const second = approval('d2', { toolName: 'commandExecution', input: null, request: {} })
  const x = call('x', 'commandExecution', { command: 'one' }, { result: 'declined', state: 'failed' })
  const y = call('y', 'commandExecution', { command: 'two' })
  assert.deepEqual([...toolApprovals([x, first, y, second])], [['x', 'denied'], ['y', 'waiting']])
  // The request can land before the call does.
  assert.deepEqual([...toolApprovals([approval('d1'), call('late', 'Bash', { command: 'git push' })])], [['late', 'waiting']])
  // Never a call of another turn or another tool, and never a question.
  assert.equal(toolApprovals([call('old', 'Bash', { command: 'git push' }, { turn: 0 }), approval('d1')]).size, 0)
  assert.equal(toolApprovals([call('read', 'Read', { file_path: 'a.js' }), approval('d1')]).size, 0)
  assert.equal(toolApprovals([call('ask', 'AskUserQuestion', {}), approval('q', { decisionKind: 'question', toolName: 'AskUserQuestion' })]).size, 0)
})

test('each App words a refusal its own way', () => {
  for (const choice of ['deny', 'decline', 'reject', 'reject_once', 'cancel']) {
    assert.equal(deniedAnswer(answered('d', choice, { options: [] })), true, choice)
  }
  for (const choice of ['allow', 'accept', 'acceptForSession', 'once', 'always', 'allow_once']) {
    assert.equal(deniedAnswer(answered('d', choice, { options: [] })), false, choice)
  }
  // An option id the App made up is read by its label.
  assert.equal(deniedAnswer(answered('d', 'opt-2', { options: [{ id: 'opt-1', label: 'Yes' }, { id: 'opt-2', label: 'Reject' }] })), true)
  assert.equal(deniedAnswer(approval('d')), false)
})

test('a denied call is not counted among the failures', () => {
  const denied = call('push', 'Bash', { command: 'git push' }, { result: 'Denied', state: 'failed' })
  const summary = activitySummary(quietRail([prompt, denied, answered('d1', 'deny')], { status: 'idle' })
    .flatMap((item) => (item.kind === 'activity' ? item.items : [item])))
  assert.equal(summary.failures, 0)
})

test('an idle turn still folds when the app subsequently stops, but an interrupted turn does not', () => {
  const command = run('test', 'npm test')
  const reply = { kind: 'message', id: 'reply', role: 'agent', text: 'CI is green.' }
  assert.deepEqual(quietRail([prompt, command, reply], { status: 'failed', lastIdlePromptId: prompt.id }).map(i => i.kind),
    ['message', 'activity', 'message'])
  assert.deepEqual(quietRail([prompt, command, reply], { status: 'failed' }).map(i => i.kind),
    ['message', 'work', 'message'])
})

test('activity reads as a short inventory of actual commands, other actions, and updates', () => {
  const items = quietRail([
    run('one', 'npm test'),
    { ...run('two', 'npm run build'), state: 'failed' },
    { ...activeStep, result: 'content' },
    { kind: 'tool', id: 'edit', name: 'Edit', input: { file_path: 'src/view.js', old_string: 'a', new_string: 'b' } },
    { kind: 'message', id: 'update', role: 'agent', text: 'Checking the logs.' },
    { kind: 'reasoning', id: 'thought' },
  ])
  assert.deepEqual(activitySummary(items), {
    label: '2 commands, 1 file change, 1 action, 1 update',
    failures: 1,
  })
  assert.deepEqual(activitySummary([{ kind: 'reasoning', id: 'thought' }]), { label: 'Thinking', failures: 0 })
  assert.deepEqual(activitySummary(quietRail([activeStep])), { label: '1 action', failures: 0 })
})

test('the chat view keeps every word the agent says and folds only its work', () => {
  const update = { kind: 'message', id: 'update', role: 'agent', text: 'Checking the logs next.' }
  const thought = { kind: 'reasoning', id: 'thought', text: 'hmm' }
  const read = { kind: 'tool', id: 'read', name: 'Read', input: { file_path: 'a.js' }, result: 'x' }
  const command = run('test', 'npm test')
  const reply = { kind: 'message', id: 'reply', role: 'agent', text: 'CI is green.' }
  const rail = workRail([prompt, update, read, thought, command, reply])
  assert.deepEqual(rail.map((item) => item.id), ['prompt', 'update', 'work-read', 'reply'])
  assert.deepEqual(rail[2].items.map((item) => item.id), ['read', 'thought', 'test'], 'thinking between steps rides in the group')
  // Thinking alone keeps its own row.
  assert.deepEqual(workRail([prompt, thought, reply]).map((item) => item.id), ['prompt', 'thought', 'reply'])
})

test('a group whose last item is live thinking is still running', () => {
  const read = { kind: 'tool', id: 'read', name: 'Read', input: {}, result: 'x' }
  assert.equal(workIsLive([read, { kind: 'reasoning-stream', id: 's' }], true), true)
  assert.equal(workIsLive([read], true), false)
  assert.equal(workIsLive([{ ...read, result: null }], false), false)
})

test('what a step showed stands after the work before it, and neighbours stand together', () => {
  const card = (blob) => ({ type: 'media', blob, mime: 'image/png', name: blob })
  const done = (id, name, shown) => ({ kind: 'tool', id, name, result: 'ok', state: 'ok', turn: 1, ...(shown ? { shown } : {}) })
  const rail = workRail([
    prompt, done('a', 'Read'), done('b', 'mcp__openremote__show', [card('1')]), done('c', 'mcp__openremote__show', [card('2')]),
    done('d', 'image_generation', [card('3')]), done('e', 'Read'), { kind: 'message', id: 'reply', role: 'agent' },
  ])
  // The picture maker keeps its step, so its card starts a group of its own.
  assert.deepEqual(rail.map((item) => (item.kind === 'work' ? item.items.map((step) => step.id) : item.cards?.map((c) => c.blob) ?? item.id)),
    ['prompt', ['a'], ['1', '2'], ['d'], ['3'], ['e'], 'reply'])
})

test('a show that failed stays a step of the work', () => {
  const rail = workRail([prompt, { kind: 'tool', id: 'a', name: 'mcp__openremote__show', result: 'No such file', state: 'failed', shown: [] }])
  assert.deepEqual(rail.map((item) => item.kind), ['message', 'work'])
})
