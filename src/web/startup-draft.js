// Take a snapshot before React replaces the early textarea. Nothing written
// in it is submitted or persisted until the same standalone session restores.
export function readStartupDraft(doc = globalThis.document) {
  const field = doc?.querySelector('#ui-recovery [data-startup-draft]')
  if (!field || field.readOnly) return null
  const edited = field.dataset.edited === 'true'
  const focused = doc.activeElement === field
  if (!edited && !focused) return null
  return {
    text: edited ? field.value : null,
    focused,
    start: field.selectionStart,
    end: field.selectionEnd,
    clear: () => {
      delete field.dataset.edited
      field.value = ''
      field.readOnly = true
    },
  }
}
