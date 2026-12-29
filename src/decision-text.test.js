import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { decisionText, machineAsk, toolTitle } from './decision-text.js'

const decision = (over = {}) => ({
  id: 'd1',
  state: 'pending',
  kind: 'approval',
  tool_name: 'Bash',
  harness_request: { command: 'cargo test --locked', description: 'run the tests' },
  options: [],
  ...over,
})

test('a question carries its own words first', () => {
  const claudeQuestion = decision({
    kind: 'question',
    tool_name: 'AskUserQuestion',
    harness_request: { questions: [{ question: 'Which tests should I run?' }] },
  })
  assert.deepEqual(decisionText(claudeQuestion), { text: 'Which tests should I run?', via: 'question' })
  // The flat key wins over the nested one, because it is the same question.
  assert.equal(decisionText(decision({ harness_request: { question: 'Pick one', title: 'T' } })).via, 'question')
})

test('a title is the next best thing a harness gives', () => {
  assert.deepEqual(decisionText(decision({ kind: 'question', harness_request: { title: 'Which database?' } })), {
    text: 'Which database?',
    via: 'title',
  })
})

test('an approval is about a command, named with its tool', () => {
  const approval = decisionText(decision())
  assert.deepEqual(approval, { text: 'Bash: cargo test --locked', via: 'command' })
  // An action word reads the same way (opencode's own vocabulary).
  assert.equal(decisionText(decision({ harness_request: { action: 'bash' } })).text, 'Bash: bash')
  // No tool name to prefix, so the command stands on its own.
  assert.equal(decisionText(decision({ tool_name: undefined })).text, 'cargo test --locked')
})

test('a description is the last words before a sentence is built', () => {
  assert.deepEqual(decisionText(decision({ harness_request: { description: 'reach the build box' } })), {
    text: 'reach the build box',
    via: 'description',
  })
})

test('a decision with no words at all still says something true', () => {
  assert.deepEqual(decisionText({ kind: 'approval', tool_name: 'Write', harness_request: {} }), {
    text: 'It wants to use Write.',
    via: 'kind',
  })
  assert.equal(decisionText({ kind: 'approval', harness_request: {} }).text, 'It is waiting on an approval.')
  assert.equal(decisionText({ kind: 'question', harness_request: {} }).text, 'It is waiting for your answer.')
  assert.equal(decisionText({ harness_request: {} }).text, 'It is waiting.')
})

test("an approval named by Codex's own item type gets a plain title", () => {
  assert.equal(toolTitle('commandExecution'), 'Command')
  assert.equal(toolTitle('fileChange'), 'File change')
  assert.equal(toolTitle('permissions'), 'Permissions')
  // A tool keeps the name its App gave it, and no name stays no name.
  assert.equal(toolTitle('Bash'), 'Bash')
  assert.equal(toolTitle('mcp__github__create_issue'), 'mcp__github__create_issue')
  assert.equal(toolTitle('toString'), 'toString')
  assert.equal(toolTitle(null), null)
  assert.equal(toolTitle(''), null)
  // The exported transcript says the same word before the command.
  const codex = decision({ tool_name: 'commandExecution', harness_request: { command: 'npm test' } })
  assert.equal(decisionText(codex).text, 'Command: npm test')
  assert.equal(decisionText({ kind: 'approval', tool_name: 'fileChange', harness_request: {} }).text, 'It wants to use File change.')
})

test("RMA's question about another machine brings its own title and text", () => {
  const request = { openremote_machine: { id: 'm1', name: 'box' }, title: 'Let agents start workers on box?', description: 'It gets the committed files.' }
  assert.deepEqual(machineAsk({ request }), { title: request.title, description: request.description })
  assert.equal(machineAsk({ request: { ...request, description: undefined } }).description, null)
  // An App's own request keeps the card it has.
  assert.equal(machineAsk({ request: { title: 'Which database?' } }), null)
  assert.equal(machineAsk({ request: undefined }), null)
  assert.equal(machineAsk(null), null)
})

test('the approval card in a chat reads its title through the same words', () => {
  const view = readFileSync(new URL('./ChatView.jsx', import.meta.url), 'utf8')
  assert.match(view, /import \{ machineAsk, toolTitle \} from '\.\/decision-text\.js'/)
  assert.match(view, /: machineAsk\(item\)\?\.title \?\? toolTitle\(item\.toolName\) \?\? 'Decision'\}/)
  assert.doesNotMatch(view, /: item\.toolName \?\? 'Decision'/)
})
