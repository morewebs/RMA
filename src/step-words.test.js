import assert from 'node:assert/strict'
import test from 'node:test'
import { elapsedLabel, groupSentence, stepLine, tensed } from './step-words.js'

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

test('the timer counts seconds, then minutes, then hours', () => {
  assert.equal(elapsedLabel(800), '0s')
  assert.equal(elapsedLabel(12_400), '12s')
  assert.equal(elapsedLabel(158_000), '2m 38s')
  assert.equal(elapsedLabel(3_840_000), '1h 4m')
  assert.equal(elapsedLabel(-5), '0s')
})
