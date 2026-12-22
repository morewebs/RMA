// The halves of the language layer that live outside the webview: the shell's
// tray and messages, and the phone's per-app language. Neither is built, so
// both answer that they are unavailable and change nothing.

const unavailable = async () => ({ status: 'unavailable' })

export const shellLanguage = Object.freeze({
  available: false,
  // (picked, system): tell the shell what the console shows.
  set: unavailable,
  // (handler): hear the shell announce a change; resolves to the unsubscribe.
  listen: async () => () => {},
})

export const phoneLanguage = Object.freeze({
  available: false,
  // Resolves to { status: 'ready', picked, system } once built.
  get: unavailable,
  // (code), '' for the phone's own.
  set: unavailable,
})
