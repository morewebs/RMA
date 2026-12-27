// "When an App hits a limit, send a request, wait, and go on": what its form
// holds, what is wrong with it, and how it reads in the list.

export const LIMIT_METHODS = ['POST', 'GET', 'PUT', 'PATCH', 'DELETE']
export const GO_ON = 'continue'
const WAIT_SECONDS = 15
const LONGEST_WAIT = 3600

/** The form's fields, from a saved automation or for a new one. */
export function limitDraft(rule = null, harness = null) {
  return {
    harness: rule?.harness ?? harness,
    workspace: rule?.workspace ?? '',
    method: rule?.method ?? 'POST',
    url: rule?.url ?? '',
    // A saved value never comes back from the computer that keeps it.
    headers: (rule?.headers ?? []).map((name) => ({ name, value: '', saved: true })),
    body: rule?.body ?? '',
    wait: String(rule?.wait_seconds ?? WAIT_SECONDS),
    text: rule?.text ?? GO_ON,
  }
}

function isWebAddress(text) {
  try {
    return ['http:', 'https:'].includes(new URL(text.trim()).protocol)
  } catch {
    return false
  }
}

/** What the request itself still needs, or null. */
export function requestProblem(draft) {
  if (!draft.url.trim()) return 'Write the address of the request.'
  if (!isWebAddress(draft.url)) return 'The address must start with http:// or https://.'
  if (draft.headers.some((header) => !header.name.trim() && header.value)) return 'Give the header a name.'
  return null
}

/** What the automation still needs, or null. */
export function limitProblem(draft) {
  if (!draft.harness) return 'Choose an App.'
  const wait = Number(draft.wait)
  return requestProblem(draft)
    ?? (draft.wait.trim() && Number.isInteger(wait) && wait >= 0 && wait <= LONGEST_WAIT ? null : `Wait between 0 and ${LONGEST_WAIT} seconds.`)
}

/** What is sent to save it or to try its request. */
export function limitRuleBody(draft, { id = null, name = '' } = {}) {
  const wait = Number(draft.wait)
  return {
    ...(id ? { id } : {}),
    name: name.trim(),
    harness: draft.harness,
    ...(draft.workspace ? { workspace: draft.workspace } : {}),
    method: draft.method,
    url: draft.url.trim(),
    headers: draft.headers.filter((header) => header.name.trim())
      .map(({ name: header, value }) => ({ name: header.trim(), ...(value ? { value } : {}) })),
    ...(draft.method !== 'GET' && draft.body.trim() ? { body: draft.body } : {}),
    wait_seconds: Number.isInteger(wait) && wait >= 0 && wait <= LONGEST_WAIT ? wait : 0,
    text: draft.text.trim(),
  }
}

export const limitTitle = (appName) => `When ${appName} hits a limit`

const seconds = (n) => (n === 1 ? '1 second' : n >= 120 && n % 60 === 0 ? `${n / 60} minutes` : `${n} seconds`)

/** What it does, in one line: "POST to localhost:3000, wait 15 seconds, send “continue”". */
export function limitSteps(rule) {
  let place = rule.url
  try { place = new URL(rule.url).host } catch { /* shown as it was written */ }
  return `${rule.method} to ${place}, ${rule.wait_seconds ? `wait ${seconds(rule.wait_seconds)}` : 'do not wait'}, send “${rule.text}”`
}

/** What the test request came to. */
export function testLine(result) {
  if (!result.status) return result.error ?? 'The request did not go through.'
  return result.ok ? `Answered ${result.status}. The chat would go on.` : `Answered ${result.status}, so the chat would not go on.`
}

const RUN_STATES = { waiting: 'Waiting', continued: 'Went on', dropped: 'You went on first', failed: 'Did not go on' }

/** One run of its history: `{ state, detail }`. */
export function limitRunWords(run) {
  const answered = run.status ? `Answered ${run.status}` : null
  return { state: RUN_STATES[run.state] ?? 'Outcome unknown', detail: run.error ?? answered }
}
