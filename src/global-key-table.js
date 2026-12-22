// The actions that are to work from any app, with the keys and the on switch
// each starts with, and which of them end a pause. Data for the features that
// own the actions: the shell binds nothing until a handler is reported and a
// key is saved.
//
// Ctrl+Alt is what AltGr sends, so the default letters are ones that type
// nothing on French, German, Spanish, Italian, Portuguese and Brazilian
// keyboards.

const action = (id, keys, on = true, resumes = null) => Object.freeze({ id, keys, on, resumes })

// `resumes` is the condition under which the action ends a pause: 'always',
// or a word its handler answers to. null never does.
export const GLOBAL_KEY_DEFAULTS = Object.freeze([
  action('island-toggle', 'Ctrl+Alt+N', false, 'opening'),
  action('island-chat', 'Ctrl+Alt+Space', true, 'always'),
  action('go-to-request', 'Ctrl+Alt+A', true, 'waiting'),
  action('outside-go-to-window', 'Ctrl+Alt+T'),
  action('capture.window', 'Ctrl+Alt+F'),
  action('island-next', 'Ctrl+Alt+Right', true, 'always'),
  action('island-prev', 'Ctrl+Alt+Left', true, 'always'),
  action('mute-sounds', 'Ctrl+Alt+S'),
  action('companion-desktop', 'Ctrl+Alt+D', true, 'going-out'),
  action('companion-looks', 'Ctrl+Alt+G', true, 'always'),
])

export function endsPause(id, now = {}) {
  const found = GLOBAL_KEY_DEFAULTS.find((each) => each.id === id)
  if (!found?.resumes) return false
  return found.resumes === 'always' || now[found.resumes] === true
}
