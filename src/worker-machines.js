// What the user said about agents starting workers on their other machines.
// The daemon keeps it by machine id: true, false, or nothing yet, which asks.

export const ASK = 'ask'
export const ALLOW = 'allow'
export const DENY = 'deny'

export const ANSWERS = [
  { id: ASK, name: 'Ask first', detail: 'You are asked in the chat the first time an agent wants to use it.' },
  { id: ALLOW, name: 'Allowed', detail: 'Agents start workers there without asking.' },
  { id: DENY, name: 'Not allowed', detail: 'Agents are told not to use it.' },
]

export function answerFor(machines, id) {
  const said = machines?.[id]
  return said === true ? ALLOW : said === false ? DENY : ASK
}

/** Every answer as the daemon takes them, with one changed. The others stay,
 *  those for machines the account no longer lists included. */
export function withAnswer(machines, id, answer) {
  const { [id]: _, ...rest } = machines ?? {}
  return answer === ASK ? rest : { ...rest, [id]: answer === ALLOW }
}

/** The answers in one line, for the machines on the list. */
export function answersLine(machines, rows) {
  const count = (answer) => rows.filter((row) => answerFor(machines, row.id) === answer).length
  const [allowed, denied] = [count(ALLOW), count(DENY)]
  if (allowed === rows.length) return rows.length === 1 ? 'Allowed.' : 'Allowed on all of them.'
  if (denied === rows.length) return rows.length === 1 ? 'Not allowed.' : 'Not allowed on any of them.'
  return [
    allowed && `Allowed on ${allowed}`,
    denied && `not allowed on ${denied}`,
    allowed + denied < rows.length && (allowed + denied ? 'asks first on the rest' : 'Asks you first'),
  ].filter(Boolean).join(', ').replace(/^n/, 'N') + '.'
}
