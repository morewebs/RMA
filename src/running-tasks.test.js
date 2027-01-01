import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import {
  askAgainIn, noteSeen, ranFor, readSeen, readTasks, shownTasks, stripWords, taskCommandLabel,
} from './running-tasks.js'
import { roomFor } from './room-above.js'

const source = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')

const running = (id) => ({ id, failed: false })
const failed = (id) => ({ id, failed: true })

function storage() {
  const kept = new Map()
  return { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => kept.set(key, value) }
}

test('a task is named by the App, then by its command', () => {
  const [named, plain, bare, over] = readTasks({ tasks: [
    { id: 'a', title: 'Start the dev server', command: 'npm run dev', state: 'running', for_ms: 5000, output: 'ready', can_stop: true },
    { id: 'b', command: "bash -lc 'npm test'", state: 'running', for_ms: 0 },
    { id: 'c', state: 'running', for_ms: -4 },
    { id: 'd', title: 'Build', state: 'failed', for_ms: 9000, can_stop: true },
  ] })
  assert.deepEqual(named, { id: 'a', title: 'Start the dev server', titleIsCommand: false, command: 'npm run dev', failed: false, forMs: 5000, output: 'ready', canStop: true })
  assert.equal(plain.title, 'npm test')
  assert.equal(plain.titleIsCommand, true)
  assert.equal(plain.command, '')
  assert.equal(plain.canStop, false)
  assert.equal(bare.title, 'Background command')
  assert.equal(bare.titleIsCommand, false)
  assert.equal(bare.forMs, 0)
  assert.equal(over.failed, true)
  assert.equal(over.canStop, false, 'one that is over has nothing to stop')
})

test('long task labels preserve the difference after shared shell setup', () => {
  const setup = 'cd Projects/RMA/RMA-app; ' + '$env:PREVIEW_OPTION="default"; '.repeat(7)
  const commands = ['npm run dev -- --port 5186', 'node scripts/sidebar-browser-preview.mjs'].map((run) => setup + run)
  const tasks = readTasks({ tasks: commands.map((command, index) => ({ id: String(index), command, state: 'running' })) })
  assert.equal(taskCommandLabel('npm run dev'), 'npm run dev')
  for (const [index, task] of tasks.entries()) {
    assert.equal(task.title, commands[index], 'the unabridged label is still available')
    const label = taskCommandLabel(task.title)
    assert.match(label, /^cd Projects\/RMA\/RMA-app; … /)
    assert.ok(label.endsWith(commands[index].slice(setup.length)))
    assert.ok(label.length <= 112)
  }
})

test('an answer that is no list shows nothing', () => {
  for (const answer of [null, {}, { tasks: 'none' }]) assert.equal(readTasks(answer), null)
  assert.deepEqual(readTasks({ tasks: [null, { id: 4, state: 'running' }, { id: 'x', state: 'done' }] }), [])
})

test('the strip counts what runs and says what failed', () => {
  assert.equal(stripWords([]), null)
  assert.equal(stripWords([running('a')]), '1 task')
  assert.equal(stripWords([running('a'), running('b'), running('c')]), '3 tasks')
  assert.equal(stripWords([failed('a')]), '1 task failed')
  assert.equal(stripWords([running('a'), running('b'), failed('c')]), '2 tasks, 1 failed')
})

test('a failure stays until it was seen, in its own chat', () => {
  const box = storage()
  const tasks = [running('a'), failed('b')]
  let seen = readSeen(box)
  assert.deepEqual(shownTasks(tasks, { chatId: 'c1', seen }), tasks)
  seen = noteSeen(seen, 'c1', tasks, box)
  assert.equal(noteSeen(seen, 'c1', tasks, box), seen, 'the same list when nothing is new')
  assert.deepEqual(shownTasks(tasks, { chatId: 'c1', seen }), [running('a')])
  assert.deepEqual(shownTasks(tasks, { chatId: 'c1', seen, held: true }), tasks, 'the open list keeps it')
  assert.deepEqual(shownTasks(tasks, { chatId: 'c2', seen }), tasks)
  assert.deepEqual(readSeen(box), ['c1/b'])
  for (let i = 0; i < 300; i += 1) seen = noteSeen(seen, 'c1', [failed(`n${i}`)], box)
  assert.equal(readSeen(box).length, 200)
})

test('the App is asked while a turn is open, a task runs or the list is open', () => {
  assert.equal(askAgainIn({ working: false, tasks: [], open: false }), null)
  assert.equal(askAgainIn({ working: false, tasks: [failed('a')], open: false }), null)
  assert.ok(askAgainIn({ working: true, tasks: [], open: false }) > 0)
  assert.ok(askAgainIn({ working: false, tasks: [running('a')], open: false }) > 0)
  assert.ok(askAgainIn({ working: false, tasks: [failed('a')], open: true }) > 0)
})

test('time goes on between answers for what runs, and stands for what failed', () => {
  assert.equal(ranFor({ failed: false, forMs: 1000 }, 50, 2050), 3000)
  assert.equal(ranFor({ failed: false, forMs: 1000 }, 50, 10), 1000)
  assert.equal(ranFor({ failed: true, forMs: 1000 }, 50, 2050), 1000)
})

test('what opens upward ends at the top of its pane', () => {
  assert.equal(roomFor({ bottom: 700, paneTop: 48 }), 644)
  assert.equal(roomFor({ bottom: 700, paneTop: -20 }), 692)
  assert.equal(roomFor({ bottom: 90, paneTop: 40 }), 120)
})

test('the strip follows privacy mode and both reduced-motion switches', () => {
  const css = source('task-strip.css')
  // Whatever moves, moves only inside both switches.
  const outside = css.replace(/@media \(prefers-reduced-motion: no-preference\) \{[\s\S]*\n\}/, '')
  assert.doesNotMatch(outside, /animation|transition/)
  for (const rule of css.matchAll(/^ {2}(html[^{]*)\{/gm)) assert.match(rule[1], /html:not\(\[data-reduce-motion\]\)/)
  const jsx = source('TaskStrip.jsx')
  for (const part of ['task.title', 'task.command', 'task.output']) {
    assert.match(jsx, new RegExp(`className="[^"]*\\bpv\\b[^"]*" title=\\{privacy \\? undefined : ${part.replace('.', '\\.')}\\}`), `${part} is veiled`)
  }
})

test('a new prompt asks for the tasks too, for a turn that ended before its status was heard', () => {
  assert.match(source('ChatView.jsx'), /<TaskStrip [^>]*prompt=\{lastPrompt\}/)
  assert.match(source('use-running-tasks.js'), /\[api, usable, chatId, status, prompt, asks, open, asked\]/)
})
