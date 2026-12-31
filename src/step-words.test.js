import assert from 'node:assert/strict'
import test from 'node:test'
import { elapsedLabel, groupSentence, heldLine, stepLine, tensed } from './step-words.js'

const tool = (name, input = {}, extra = {}) => ({ kind: 'tool', id: name, name, input, result: 'ok', state: 'ok', ...extra })

test('the agent\'s own description reads in the tense of the moment', () => {
  assert.equal(tensed('Read quiet-rail grouping logic', true), 'Reading quiet-rail grouping logic')
  assert.equal(tensed('Read quiet-rail grouping logic', false), 'Read quiet-rail grouping logic')
  assert.equal(tensed('Check event timestamp shape', false), 'Checked event timestamp shape')
  assert.equal(tensed('Serve the page locally', true), 'Serving the page locally')
  assert.equal(tensed('Run the console tests', false), 'Ran the console tests')
  assert.equal(tensed('Stop the server', true), 'Stopping the server')
  assert.equal(tensed('Copy files', false), 'Copied files')
  assert.equal(tensed('Size chat files', false), 'Sized chat files')
  // Not a verb it knows: left exactly as the agent wrote it.
  assert.equal(tensed('Git status of the worktree', true), 'Git status of the worktree')
  const bash = tool('Bash', { command: 'git status', description: 'Show working tree status' })
  assert.equal(stepLine(bash, true), 'Showing working tree status')
  assert.equal(stepLine(bash), 'Showed working tree status')
})

test('a step without a description says what it did to what', () => {
  assert.equal(stepLine(tool('commandExecution', { command: "bash -lc 'npm test'" })), 'Ran npm test')
  assert.equal(stepLine(tool('commandExecution', { command: 'npm test' }), true), 'Running npm test')
  assert.equal(stepLine(tool('Read', { file_path: 'C:\\repo\\src\\chatview.css' })), 'Read chatview.css')
  assert.equal(stepLine(tool('read', { filePath: '/repo/src/App.jsx' }), true), 'Reading App.jsx')
  assert.equal(stepLine(tool('Edit', { file_path: 'src/a.js', old_string: 'a', new_string: 'b' })), 'Edited a.js')
  assert.equal(stepLine(tool('Write', { file_path: 'docs/x.md', content: 'hi' })), 'Wrote x.md')
  assert.equal(stepLine(tool('Grep', { pattern: 'workLabel' })), 'Searched for workLabel')
  assert.equal(stepLine(tool('webfetch', { url: 'https://docs.rs/serde' })), 'Fetched docs.rs')
  assert.equal(stepLine(tool('TodoWrite', { todos: [] })), 'Updated the plan')
  assert.equal(stepLine(tool('mcp__claude-artifacts__guide', {})), 'Used claude-artifacts: guide')
  assert.equal(stepLine(tool('mcp__openremote__browser_click', { element: 'Sign in' })), 'Browser · click')
  assert.equal(stepLine(tool('mystery')), 'Used mystery')
})

test('RMA plugin activity uses the app name in rows, approvals and summaries', () => {
  const step = tool('mcp__openremote__context-mode__ctx_execute')
  const command = tool('Bash', { command: 'ls' })
  assert.equal(stepLine(step), 'Used RMA: context-mode ctx execute')
  assert.equal(stepLine(step, true), 'Using RMA: context-mode ctx execute')
  assert.equal(heldLine(step), 'RMA: context-mode ctx execute')
  assert.equal(groupSentence([step, step, command, command, step]), 'Used RMA 3 times, ran 2 commands')
})

test('a finished group reads as one sentence, kinds in the order they came', () => {
  assert.equal(groupSentence([
    tool('Grep', { pattern: 'x' }),
    tool('Read', { file_path: 'health_monitor.py' }),
    tool('Bash', { command: 'ls' }),
    tool('Bash', { command: 'pwd' }),
  ]), 'Searched code, read health_monitor.py, ran 2 commands')
  assert.equal(groupSentence([tool('Bash', { command: 'ls' }), tool('mcp__claude-artifacts__guide'), tool('mcp__claude-artifacts__publish')]),
    'Ran a command, used claude-artifacts 2 times')
  assert.equal(groupSentence([
    tool('Write', { file_path: 'index.html', content: '<p>' }),
    tool('Bash', { command: 'serve' }, { result: null }),
    tool('mcp__browser__open'),
    tool('Read', { file_path: 'a.js' }),
    tool('Read', { file_path: 'b.js' }),
    tool('Grep', { pattern: 'x' }, { state: 'failed' }),
  ]), 'Wrote index.html, ran a command, used browser and 3 more actions, 1 failed, 1 stopped')
  assert.equal(groupSentence([tool('Read', { file_path: 'a.js' }), tool('Read', { file_path: 'b.js' })]), 'Read 2 files')
  assert.equal(groupSentence([tool('Read', { file_path: 'a.js' }), tool('Read', { file_path: 'a.js' })]), 'Read a.js')
  assert.equal(groupSentence([]), '')
})

test('a call that waits for a decision, or was denied, never reads as run, stopped or failed', () => {
  const waiting = tool('Bash', { command: 'git push' }, { result: null, approval: 'waiting' })
  // A denied call comes back as an error result; it is still a denial, not a failure.
  const denied = tool('Bash', { command: 'git push' }, { result: 'Denied', state: 'failed', approval: 'denied' })
  const read = tool('Read', { file_path: 'a.js' })
  assert.equal(groupSentence([waiting]), 'A command is waiting for your decision')
  assert.equal(groupSentence([denied]), 'A command was denied')
  assert.equal(groupSentence([denied, denied]), '2 commands were denied')
  assert.equal(groupSentence([waiting, tool('Edit', { file_path: 'a.js', old_string: 'a', new_string: 'b' }, { result: null, approval: 'waiting' })]),
    '2 steps are waiting for your decision')
  assert.equal(groupSentence([tool('Write', { file_path: 'x.md', content: 'hi' }, { result: null, approval: 'waiting' })]),
    'A file change is waiting for your decision')
  assert.equal(groupSentence([tool('mcp__browser__open', {}, { result: null, approval: 'denied' })]), 'A step was denied')
  // Beside work that did happen, the held calls are counted, never folded into it.
  assert.equal(groupSentence([read, waiting]), 'Read a.js, 1 waiting for your decision')
  assert.equal(groupSentence([read, denied]), 'Read a.js, 1 denied')
  assert.equal(groupSentence([denied, waiting]), 'A command was denied, 1 waiting for your decision')
  assert.equal(groupSentence([
    read,
    tool('Bash', { command: 'ls' }),
    tool('Bash', { command: 'serve' }, { result: null }),
    tool('Grep', { pattern: 'x' }, { state: 'failed' }),
    denied,
    waiting,
  ]), 'Read a.js, ran 2 commands, searched code, 1 failed, 1 stopped, 1 denied, 1 waiting for your decision')
})

test('a held step is named for what it would do, not as something done', () => {
  assert.equal(heldLine(tool('Bash', { command: 'git status', description: 'Show working tree status' })), 'Show working tree status')
  assert.equal(heldLine(tool('commandExecution', { command: "bash -lc 'npm test'" })), 'npm test')
  assert.equal(heldLine(tool('Bash', {})), 'A command')
  assert.equal(heldLine(tool('Edit', { file_path: 'src/a.js', old_string: 'a', new_string: 'b' })), 'a.js')
  assert.equal(heldLine(tool('mcp__claude-artifacts__publish_files', {})), 'claude-artifacts: publish files')
  assert.equal(heldLine(tool('mystery')), 'mystery')
})

test('the timer counts seconds, then minutes, then hours', () => {
  assert.equal(elapsedLabel(800), '0s')
  assert.equal(elapsedLabel(12_400), '12s')
  assert.equal(elapsedLabel(158_000), '2m 38s')
  assert.equal(elapsedLabel(3_840_000), '1h 4m')
  assert.equal(elapsedLabel(-5), '0s')
})

test('a call without a result still runs while its turn goes on, and stopped once it is over', () => {
  const agent = { kind: 'tool', id: 'a', name: 'Agent', input: { description: 'File Reader' }, result: null }
  const read = { kind: 'tool', id: 'r', name: 'Read', input: { file_path: 'a.js' }, result: 'text' }
  assert.equal(groupSentence([agent], true), 'Ran an agent, still running')
  assert.equal(groupSentence([read, agent], true), 'Read a.js, ran an agent, 1 still running')
  assert.equal(groupSentence([agent]), 'Ran an agent, 1 stopped')
})

test('showing, making a picture and working on an artifact read as what they are', () => {
  assert.equal(stepLine(tool('mcp__openremote__show', { path: 'out/board.png' })), 'Showed board.png')
  assert.equal(stepLine(tool('mcp__openremote__show', { screenshot: true }), true), 'Showing you something')
  assert.equal(stepLine(tool('image_generation')), 'Made a picture')
  assert.equal(stepLine(tool('mcp__openremote__artifact_create', { title: 'Notes' })), 'Made an artifact')
  assert.equal(stepLine(tool('mcp__openremote__artifact_edit', { id: 'a' })), 'Changed an artifact')
})
