// Keep plain choice IDs for older clients and generic plugin decisions.
// Grouped responses are versioned because the same value is replayed in history.
const PREFIX = '\u0000or-question/1:'
export const questionResponse = (answers) => PREFIX + JSON.stringify(answers == null ? { skip: true } : { answers })

const words = (v) => typeof v === 'string' && v.trim() ? v : ''
const list = (v) => Array.isArray(v) ? v : []
const options = (values) => list(values).flatMap((option) => {
  const label = words(option?.label)
  return label ? [{ id: words(option.id) || label, label, description: words(option.description) }] : []
})

export function chatQuestion(item) {
  const request = item?.request ?? {}
  const input = item?.input ?? request.input
  const questions = list(input?.questions ?? request.questions)
  if (item?.decisionKind !== 'question' && !(item?.decisionKind == null && questions.length)) return null
  const claude = item.toolName === 'AskUserQuestion' || request.tool_name === 'AskUserQuestion'
  const codex = request.method === 'item/tool/requestUserInput' || request.method === 'request_user_input_async'
  const muse = request.method === 'userInput/request'
  const openCode = request.kind === 'question' && questions.length > 0
  const form = request.kind === 'form'
  const pi = request.type === 'extension_ui_request'
  const structured = request.openremote_question_v1 === true && (claude || codex || muse || openCode || form || pi)
  const fields = (structured || !item.pending ? questions : questions.slice(0, 1)).map((question, index) => {
    const choices = options(question?.options)
    return {
      text: words(question?.question) || words(question?.header) || 'Choose an answer',
      options: choices.length ? choices : index === 0 ? options(item.options) : [],
      multiple: structured && !codex && Boolean(question?.multiSelect ?? question?.multiple),
      other: structured && (claude || muse || (codex && question?.isOther === true) ||
        (openCode && question?.custom !== false) || (form && question?.custom === true)),
      textOnly: structured && codex && !choices.length,
    }
  })
  if (!fields.length) {
    fields.push({
      text: words(input?.question) || words(request.question) || words(input?.title) || words(request.title) || words(item.toolName) || 'Choose an answer',
      options: options(request.options?.[0]?.id ? request.options : item.options),
      multiple: structured && form && request.multiple === true,
      textOnly: structured && pi && ['input', 'editor'].includes(request.method),
      initialText: pi ? words(request.prefill) : '',
      placeholder: pi ? words(request.placeholder) : '',
      other: false,
    })
  }
  const typed = structured && request.openremote_question_v2 === true
  return {
    fields, structured, typed, unsupportedForm: form && request.form_unsupported === true,
    blocking: request.openremote_nonblocking_question !== true,
    canSkip: structured && (claude || codex || muse || pi),
    canReplyWithText: typed && request.openremote_question_free_reply === true,
  }
}

export const submitQuestion = (model, answers) => model.typed
  ? answers == null ? { kind: 'skip' } : { kind: 'answers', answers }
  : model.structured ? questionResponse(answers) : answers[0][0]

export function activeQuestions(timeline) {
  return timeline.flatMap((item) => {
    const model = item.kind === 'decision' && item.pending ? chatQuestion(item) : null
    return model ? [{ item, model }] : []
  })
}

const CLOSED = { person: 'Dismissed by you', app: 'Closed by the App' }

export function questionOutcome(item, model) {
  if (item.pending) return { label: 'Needs your input', answers: [] }
  const reply = item.questionReply
  if (reply?.kind === 'text') return { label: 'Replied', answers: [], text: reply.text }
  if (reply?.kind === 'skip') return { label: 'Skipped', answers: [] }
  const mapped = (groups) => ({ label: 'Answered', answers: groups.map((group, i) =>
    group.map((id) => model.fields[i]?.options.find((o) => o.id === id)?.label ?? id)) })
  if (reply?.kind === 'answers') return mapped(reply.answers)
  const choice = item.answeredChoice
  if (choice == null) return { label: CLOSED[item.closedBy] ?? 'Unanswered', answers: [] }
  if (choice.startsWith(PREFIX)) {
    try {
      const response = JSON.parse(choice.slice(PREFIX.length))
      if (response.skip === true) return { label: 'Skipped', answers: [] }
      if (Array.isArray(response.answers) && response.answers.every((a) => Array.isArray(a) && a.every((v) => typeof v === 'string'))) {
        return mapped(response.answers)
      }
      if (typeof response.text === 'string') return { label: 'Replied', answers: [], text: response.text }
    } catch { /* An older choice can still be shown as a label. */ }
  }
  return { label: 'Answered', answers: [[model.fields[0]?.options.find((o) => o.id === choice)?.label ?? choice]] }
}
