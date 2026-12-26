// What a message typed while an App waits for an answer does. Sent, it is the
// answer, together with what is already picked on the question's card. Closing
// the question instead is a choice of its own ("Dismiss and send"). Pure:
// tested without a DOM.

const EMPTY = { selected: [], other: false, text: '' }

const takesOwnWords = (field) => Boolean(field?.other || field?.textOnly)
const valueAt = (draft, index) => draft?.values?.[index] ?? EMPTY
const ownWords = (field, value) => (value.other || field.textOnly ? value.text.trim() : '')
const pickedLabels = (field, value) => value.selected.map((at) => field.options[at]?.label).filter(Boolean)

/// The answer of one question as its card has it.
function groupOf(field, value) {
  return [...value.selected.map((at) => field.options[at]?.id), ownWords(field, value)].filter(Boolean)
}

/// The same with the message added. A question that takes one answer gets the
/// picked words and the message as that one.
function groupWith(field, value, text) {
  const own = [ownWords(field, value), text].filter(Boolean).join('\n\n')
  return field.multiple
    ? [...value.selected.map((at) => field.options[at]?.id).filter(Boolean), own]
    : [[...pickedLabels(field, value), own].join('\n\n')]
}

const answered = (field, value) => groupOf(field, value).length > 0

/// Whether anything is picked or written on the card yet.
export const hasPicks = (model, draft) => model.fields.some((field, index) => answered(field, valueAt(draft, index)))

/// Whether the message can be the answer to what the card shows now.
export function acceptsText(model, draft) {
  return Boolean(model?.canReplyWithText || (model?.structured && takesOwnWords(model.fields[draft?.step ?? 0])))
}

/// What Enter does with the message:
/// - `{ reply }` or `{ answers }` answers the App;
/// - `{ draft }` fills the question on the card and goes to the next one that
///   has no answer yet, for an App that takes the answers only together;
/// - null when this question takes no text.
export function answerWith(model, draft, message) {
  const text = message.trim()
  if (!text || !acceptsText(model, draft)) return null
  const { fields } = model
  if (model.canReplyWithText && !hasPicks(model, draft)) return { reply: { kind: 'text', text } }
  const step = draft?.step ?? 0
  const field = fields[step]
  if (takesOwnWords(field)) {
    const open = fields.findIndex((other, index) => index !== step && !answered(other, valueAt(draft, index)))
    if (open < 0) {
      return { answers: fields.map((other, index) => (index === step
        ? groupWith(other, valueAt(draft, index), text) : groupOf(other, valueAt(draft, index)))) }
    }
    if (!model.canReplyWithText) {
      const value = valueAt(draft, step)
      const own = groupWith(field, value, text).at(-1)
      return { draft: {
        step: open,
        values: fields.map((_, index) => (index === step
          ? { selected: field.multiple ? value.selected : [], other: !field.textOnly, text: own }
          : valueAt(draft, index))),
      } }
    }
  }
  const picks = fields.flatMap((other, index) => {
    const value = valueAt(draft, index)
    const words = [...pickedLabels(other, value), ownWords(other, value)].filter(Boolean)
    return words.length ? [`${other.text}\n${words.join(', ')}`] : []
  })
  return { reply: { kind: 'text', text: [...picks, text].join('\n\n') } }
}

/// The line over the message box while a question is open.
export function answerLine(model, draft, { attached = false } = {}) {
  if (!acceptsText(model, draft)) return 'This question takes only the answers it lists.'
  if (attached) return 'An answer can only be text.'
  return hasPicks(model, draft) ? 'Your message is sent with what you picked.' : 'Your message answers the question.'
}
