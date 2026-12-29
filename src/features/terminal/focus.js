const FIELDS = new Set(['INPUT', 'TEXTAREA', 'SELECT'])

/** Whether somebody types in a field outside `root`: a terminal does not take the keyboard from them. */
export function typesElsewhere(root, at = globalThis.document?.activeElement) {
  return Boolean(at && !root?.contains(at) && (FIELDS.has(at.tagName) || at.isContentEditable))
}
