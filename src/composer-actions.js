// The + menu brings things into the message; what the chat does is in the /
// menu. A row is here only when this message box can act on it now.
//
// `page` is the web page open in the browser, `pages` how many there are.
export function composerActions({
  images = true, mobile = false, clipboard = false, reference = true, page = null, pages = 0,
  work = false, changes = null, chats = false, pluginActions = [],
} = {}) {
  return [
    ...(images && mobile ? [{ id: 'camera', name: 'Camera', icon: 'camera', group: 'Add', tile: true }] : []),
    ...(images && mobile ? [{ id: 'photos', name: 'Photos', icon: 'photos', group: 'Add', tile: true }] : []),
    mobile
      ? { id: 'files', name: 'Files', icon: 'files', group: 'Add', tile: true, note: 'PDF, Word, spreadsheets and text up to 10 MB' }
      : { id: 'files', name: images ? 'Files and photos' : 'Files', icon: 'files', group: 'Add', note: 'PDF, Word, spreadsheets and text up to 10 MB' },
    // A computer pastes with its keyboard; a phone has no key for it.
    ...(clipboard && mobile ? [{ id: 'clipboard', name: 'Paste from clipboard', icon: 'clipboard', group: 'Work' }] : []),
    ...(page ? [{ id: 'page', name: page.title || page.url, icon: 'browser', group: 'Work', veiled: true, beside: true }] : []),
    ...(pages > 1 ? [{ id: 'pages', name: 'Another open page', icon: 'browser', group: 'Work', more: true }] : []),
    ...(work ? [{ id: 'work', name: 'Issue or pull request', icon: 'issue', group: 'Work', more: true }] : []),
    ...(work ? [{ id: 'changes', name: 'Uncommitted changes', icon: 'changes', group: 'Work', ...changes }] : []),
    ...(chats ? [{ id: 'chats', name: 'Another chat', icon: 'chat', group: 'Work', more: true }] : []),
    ...(reference ? [{ id: 'reference', name: 'File from this project', icon: 'reference', group: 'Work', hint: '@' }] : []),
    ...pluginActions.map(a => ({ ...a, id: `plugin:${a.id}`, icon: 'plugin', detail: a.pluginName, group: 'Tools' })),
  ]
}

export function beginCompletion(text, start, end, marker) {
  const from = Math.max(0, Math.min(text.length, start ?? text.length))
  const to = Math.max(from, Math.min(text.length, end ?? from))
  const prefix = from > 0 && !/\s/.test(text[from - 1]) ? ' ' : ''
  return { text: text.slice(0, from) + prefix + marker + text.slice(to), caret: from + prefix.length + marker.length }
}
