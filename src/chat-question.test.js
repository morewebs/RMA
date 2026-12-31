import assert from 'node:assert/strict'
import test from 'node:test'
import { foldEvents, chatFromSession, mergeSessionIntoChat } from './state/reducer.js'
import { chatMarkdown } from './chat-markdown.js'
import { quietRail } from './quiet-rail.js'
import { activeQuestions, chatQuestion, questionResponse, questionOutcome, submitQuestion } from './chat-question.js'
import { composerDelivery } from './chat-send.js'
import { acceptsText, answerWith } from './composer-answer.js'
import { createQuestionDrafts } from './question-drafts.js'

const decision = {
  id: 'choice', turn: 1, kind: 'question', state: 'pending', tool_name: 'AskUserQuestion',
  harness_request: { tool_name: 'AskUserQuestion', openremote_question_v1: true, input: { questions: [
    { question: 'Which region?', options: [{ label: 'Paris, France', description: 'Primary' }] },
    { question: 'What should run?', multiSelect: true, options: [{ label: 'Lint' }, { label: 'Tests' }] },
  ] } },
}
const chat = (events) => foldEvents(chatFromSession({ id: 'chat', status: 'waiting' }), [
  { type: 'decision.requested', decision }, ...events,
])

test('replays every question and the answers without splitting a label at a comma', () => {
  const choice = questionResponse([['Paris, France'], ['Lint', 'Tests']])
  const state = chat([{ type: 'decision.responded', decision_id: 'choice', choice }])
  const item = state.timeline[0]
  const model = chatQuestion(item)
  assert.equal(model.fields[0].options[0].description, 'Primary')
  assert.equal(model.fields[1].multiple, true)
  assert.deepEqual(questionOutcome(item, model).answers, [['Paris, France'], ['Lint', 'Tests']])
  const markdown = chatMarkdown(state).text
  assert.match(markdown, /Which region\?[\s\S]*Paris, France[\s\S]*What should run\?[\s\S]*Lint, Tests/)
})

test('ending the turn leaves the original question but retires its controls', () => {
  const state = chat([{ type: 'turn.completed', turn: 1 }])
  assert.equal(state.pendingDecisionId, null)
  assert.equal(questionOutcome(state.timeline[0], chatQuestion(state.timeline[0])).label, 'Unanswered')
})

test('a Muse question takes one option, several, or words of the person\'s own', () => {
  const model = chatQuestion({ decisionKind: 'question', pending: true, toolName: 'request_user_input', request: {
    method: 'userInput/request', openremote_question_v1: true, questions: [
      { id: 'db', header: 'Database', question: 'Which database?', multiple: false, options: [{ label: 'SQLite', description: 'One file' }] },
      { id: 'extras', question: 'What else?', multiple: true, options: [{ label: 'Tests' }, { label: 'Docs' }] },
    ],
  } })
  assert.equal(model.structured, true)
  assert.deepEqual(model.fields.map((field) => [field.text, field.multiple, field.other]), [
    ['Which database?', false, true], ['What else?', true, true],
  ])
  assert.equal(model.fields[0].options[0].description, 'One file')
  assert.equal(model.canSkip, true)
})

test('a flat OpenCode form uses native option values and its own prompt', () => {
  const question = chatQuestion({ decisionKind: 'question', request: {
    kind: 'form', multiple: true, question: 'What to deploy?', openremote_question_v1: true,
  }, options: [{ id: 'web', label: 'Website' }] })
  assert.equal(question.fields[0].text, 'What to deploy?')
  assert.equal(question.fields[0].multiple, true)
  assert.deepEqual(question.fields[0].options[0], { id: 'web', label: 'Website', description: '' })
})

test('OpenCode choice forms preserve all fields and submit native values in order', () => {
  const model = chatQuestion({ pending: true, decisionKind: 'question', request: {
    kind: 'form', openremote_question_v1: true, openremote_question_v2: true,
    questions: [
      { id: 'hosting', question: 'Where should this run?', options: [{ id: 'managed', label: 'Managed hosting' }] },
      { id: 'features', question: 'What should it include?', multiple: true, custom: true,
        options: [{ id: 'backup', label: 'Daily backups' }] },
    ],
  } })
  assert.deepEqual(model.fields.map(({ text, multiple, other }) => [text, multiple, other]), [
    ['Where should this run?', false, false], ['What should it include?', true, true],
  ])
  assert.deepEqual(submitQuestion(model, [['managed'], ['backup', 'Custom option']]), {
    kind: 'answers', answers: [['managed'], ['backup', 'Custom option']],
  })
})

test('an older daemon still receives its original choice ID', () => {
  const model = chatQuestion({
    pending: true, decisionKind: 'question', toolName: 'AskUserQuestion',
    input: decision.harness_request.input,
  })
  assert.equal(model.structured, false)
  assert.equal(model.canSkip, false)
  assert.equal(model.fields.length, 1)
  assert.equal(model.fields[0].options[0].id, 'Paris, France')
})

test('an idle snapshot retires a stranded card and clears its pending ID', () => {
  const state = mergeSessionIntoChat(chat([]), { id: 'chat', status: 'idle', updated_at: 10 })
  assert.equal(state.pendingDecisionId, null)
  assert.equal(state.timeline[0].state, 'retired')
})

test('the question card takes the place of its raw tool, not other tool records', () => {
  const state = chat([])
  const input = decision.harness_request.input
  const tool = { kind: 'tool', name: 'AskUserQuestion', input, turn: 1, id: 'tool-1' }
  const anotherTurn = { ...tool, turn: 2, id: 'tool-2' }
  const rail = quietRail([tool, ...state.timeline, anotherTurn], state)
  assert.deepEqual(rail.map(item => item.id), ['choice', 'work-tool-2'])
})

test('typed replies replay as replies, not messages or tool choice strings', () => {
  const reply = { kind: 'text', text: 'Use the host we already have.' }
  const state = chat([{ type: 'decision.responded', decision_id: 'choice', reply, choice: 'compatibility fallback' }])
  assert.deepEqual(questionOutcome(state.timeline[0], chatQuestion(state.timeline[0])),
    { label: 'Replied', text: reply.text, answers: [] })
  assert.match(chatMarkdown(state).text, /\*\*Reply:\*\* Use the host we already have\./)
  const typed = chatQuestion({
    ...state.timeline[0], request: { ...decision.harness_request, openremote_question_v2: true },
  })
  assert.deepEqual(submitQuestion(typed, [['Paris, France']]), { kind: 'answers', answers: [['Paris, France']] })
})

test('a Codex async question stays answerable during work and takes a typed answer instead of queuing', () => {
  const request = {
    method: 'request_user_input_async', openremote_question_v1: true, openremote_question_v2: true,
    openremote_nonblocking_question: true,
    input: { questions: [{ question: 'Where?', options: [{ label: 'Local' }], isOther: true }] },
  }
  const state = foldEvents(chatFromSession({ id: 'chat', status: 'working' }), [
    { type: 'decision.requested', decision: { ...decision, tool_name: request.method, harness_request: request } },
    { type: 'tool.started', tool_use_id: 'search', name: 'search' },
  ])
  const [{ model }] = activeQuestions(state.timeline)
  assert.equal(model.blocking, false)
  assert.equal(model.fields[0].options[0].label, 'Local')
  assert.equal(composerDelivery('working', { blocking: model.blocking, takesText: acceptsText(model) }).send, 'answer')
  const result = answerWith(model, undefined, 'Elsewhere')
  assert.deepEqual(submitQuestion(model, result.answers), { kind: 'answers', answers: [['Elsewhere']] })
  assert.deepEqual(submitQuestion(model, null), { kind: 'skip' })
})

test('a message answers the open question, or waits; only an explicit choice closes it', () => {
  const optional = { ...decision, id: 'optional', harness_request: {
    ...decision.harness_request, openremote_nonblocking_question: true,
  } }
  const state = chat([{ type: 'decision.requested', decision: optional }])
  assert.deepEqual(composerDelivery(state.status, { blocking: true, takesText: true }), { send: 'answer', steer: 'answer' })
  assert.deepEqual(composerDelivery(state.status, { blocking: true, takesText: false }), { send: null, steer: null },
    'a question that takes no text is never closed by Enter')
  assert.deepEqual(composerDelivery('working', { blocking: false, takesText: false }), { send: 'queue', steer: 'steer' })
  assert.deepEqual(composerDelivery('working', { blocking: false, takesText: true }), { send: 'answer', steer: 'answer' })
  foldEvents(state, [{ type: 'decision.retired', decision_id: 'choice' }, { type: 'session.status_changed', status: 'working' }])
  assert.equal(state.pendingDecisionId, 'optional')
  assert.equal(questionOutcome(state.timeline[0], chatQuestion(state.timeline[0])).label, 'Closed by the App')
  foldEvents(state, [{ type: 'decision.retired', decision_id: 'optional', by: 'person' }])
  assert.equal(questionOutcome(state.timeline[1], chatQuestion(state.timeline[1])).label, 'Dismissed by you')
  assert.deepEqual(composerDelivery(state.status, null), { send: 'queue', steer: 'steer' })
})

test('answer draft lives outside the mounted card and clears per decision', () => {
  const drafts = createQuestionDrafts(2)
  drafts.write('choice', () => ['Paris, France'])
  drafts.write('other', () => ['Keep'])
  assert.deepEqual(drafts.read('choice'), ['Paris, France'])
  drafts.clear('choice')
  assert.equal(drafts.read('choice'), undefined)
  assert.deepEqual(drafts.read('other'), ['Keep'])
})
