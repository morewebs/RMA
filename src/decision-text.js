// Read native decision words for the full transcript export.

/** A string field of an object, when it is a usable string. */
function str(object, key) {
  const value = object?.[key]
  return typeof value === 'string' && value.trim() ? value : null
}

// Codex names an approval by its own item type, and those are identifiers
// rather than words. Every other tool keeps the name its App gave it.
const ITEM_TYPE_TITLES = new Map([
  ['commandExecution', 'Command'],
  ['fileChange', 'File change'],
  ['permissions', 'Permissions'],
])

/** The tool a decision is about, as its card's title reads; null with no name. */
export function toolTitle(name) {
  if (typeof name !== 'string' || !name.trim()) return null
  return ITEM_TYPE_TITLES.get(name) ?? name
}

/**
 * The words one pending decision carries, from whichever shape the harness
 * used, with the fallbacks that keep a row honest when a harness gives none.
 *
 * Priority: a question's own text, then a title, then the command or action
 * the approval is about, prefixed by the tool's name so a bare command line
 * reads as something a harness wants to run, then a description, then a
 * sentence built from the kind. `via` says which one answered, so the tests
 * pin the order rather than only the output.
 */
export function decisionText(decision) {
  const request = decision?.harness_request ?? {}
  const input = request.input ?? request
  const tool = toolTitle(str(decision, 'tool_name') ?? str(request, 'tool_name'))
  const question = str(input, 'question') ?? str(input.questions?.[0], 'question') ?? str(request, 'question')
  if (question) return { text: question, via: 'question' }
  const title = str(input, 'title') ?? str(request, 'title')
  if (title) return { text: title, via: 'title' }
  const command = str(input, 'command')
  if (command) return { text: tool ? `${tool}: ${command}` : command, via: 'command' }
  const action = str(request, 'action')
  if (action) return { text: tool ? `${tool}: ${action}` : action, via: 'action' }
  const description = str(input, 'description') ?? str(request, 'description')
  if (description) return { text: description, via: 'description' }
  if (decision?.kind === 'approval') {
    return { text: tool ? `It wants to use ${tool}.` : 'It is waiting on an approval.', via: 'kind' }
  }
  if (decision?.kind === 'question') return { text: 'It is waiting for your answer.', via: 'kind' }
  return { text: 'It is waiting.', via: 'kind' }
}

const TARGET_FIELDS = ['command', 'file_path', 'path', 'url', 'query', 'pattern', 'prompt']

/** What an approval is for, in one line: the tool and the first thing it names. */
export function approvalTarget(decision) {
  const request = decision?.harness_request ?? {}
  const input = request.input ?? request
  const tool = toolTitle(str(decision, 'tool_name') ?? str(request, 'tool_name')) ?? 'Tool'
  const value = TARGET_FIELDS.map((field) => str(input, field)).find(Boolean)
  return value ? `${tool} \u00b7 ${value}` : tool
}
