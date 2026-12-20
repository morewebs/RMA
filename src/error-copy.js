// What a caught error says on screen, in the console's own voice.
//
// The client's own failures (a timeout, a connection that never answered)
// already arrive as sentences this app wrote. The daemon's errors are the
// daemon's words, and they are quoted as such rather than adopted as the
// app's own: the reader should be able to tell which voice they are seeing.
// No line here is a bare status code, none says "something went wrong", and a
// cause the console does not know says so instead of inventing one.
//
// The third voice is the console's own check (`consoleError`): a sentence the
// app wrote and must not hand to another mouth. It is repeated without quotes
// and without a culprit. An error that carries neither a status nor that mark
// gets the neutral sentence below - the console could not do the thing, and
// the words it was handed are quoted, with no claim about who said them.
//
// No line promises an action either. The control beside the line (a retry, a
// dismiss, the pane's own button) is what offers it, and a sentence that names
// an action the view does not draw would be a second lie on top of the first.

const TIMEOUT = 'The console got no answer in time.'

/// The `code` of a mutation the daemon took and had not finished when the
/// console stopped asking: its receipt still said `accepted`. Whether it went
/// through is not known yet, so it is neither a success nor a refusal.
export const STILL_WORKING = 'still_working'

export const UNREACHABLE = 'The console could not reach its daemon.'

const NETWORK = /failed to fetch|fetch failed|network ?error|load failed|err_connection/i

const trimDot = (said) => said.replace(/[.!?]+$/, '')

/// An error the console raised itself: a check it made, a shape it refused.
/// The mark is what lets `errorCopy` repeat the sentence as the app's own
/// rather than quoting it as somebody else's.
export function consoleError(message) {
  const error = new Error(String(message ?? ''))
  error.voice = 'console'
  return error
}

/// The sentence for a caught error: what failed, whose words are being shown,
/// and what a person can reasonably do about it.
export function errorCopy(err) {
  // A thrown string is somebody else's words, taken as a quote and no further.
  if (typeof err === 'string' && err.trim()) {
    return `The console could not do this: \u201c${trimDot(err.trim())}\u201d.`
  }
  const status = typeof err?.status === 'number' ? err.status : null
  const said = typeof err?.message === 'string' ? err.message.trim() : ''
  // The console wrote this one itself, so it is repeated rather than quoted.
  // TIMEOUT carries its own period now, so the sentence is not doubled.
  // Two voices say it: the daemon client's own timeout ('The daemon did not answer in
  // time', marked `code: 'timeout'` beside `status: 0`) and the console's shorter
  // sentence. Both are this app's words, so neither may be quoted as the daemon's: a
  // timeout that carried no status used to fall through to the neutral line, and one
  // that carries `status: 0` would otherwise be read as a refusal.
  if (err?.code === 'timeout' || said.startsWith(TIMEOUT)) return `${TIMEOUT} Try again.`
  // The daemon has it and has not said how it ended: not a refusal, and not
  // known to have worked either, so a send is not repeated on a guess.
  if (err?.code === STILL_WORKING) {
    return 'The daemon took this but has not finished it yet, so whether it went through is not known.'
  }
  // The stream's own close line: a status with no words around it. Only the
  // statuses a reconnect can fix are called a drop that is healing itself; a 404 (a
  // daemon that no longer serves that route) or a 403 would promise a recovery that
  // never comes.
  const stream = said.match(/^SSE HTTP (\d+)$/)
  if (stream) {
    const code = Number(stream[1])
    if (code >= 500) return 'The live stream to the daemon dropped. The console is reconnecting on its own.'
    return `The daemon refused the live stream (HTTP ${code}). Try again, or reconnect from Settings.`
  }
  // Status 0 is the client's own mark for "nothing came back": not a refusal, and
  // not a status it could quote. Every other status is an answer the daemon gave.
  if (status === 0) return `${UNREACHABLE} Check that it is running, then try again.`
  if (status != null) {
    // `call()` puts the daemon's own sentence in the message and keeps the
    // status beside it. A message that is only the status means the daemon
    // answered with nothing to read.
    const reason = said && !/^HTTP \d+$/.test(said) ? said : ''
    return reason
      ? `The daemon refused this: \u201c${reason}\u201d.`
      : `The daemon answered ${status} and gave no reason for it.`
  }
  // No status: the request never reached the daemon (a closed port, a socket
  // the webview dropped), or what was thrown was not an Error at all. The test is
  // the message, not the error's class: `instanceof TypeError` was read as proof
  // that the request never landed, so a shape bug in the console's own code told the
  // person their daemon was down and sent them to restart a process that was fine.
  if (NETWORK.test(said)) {
    return `${UNREACHABLE} Check that it is running, then try again.`
  }
  if (!said) return 'The console does not know why this failed. Try again.'
  // The console's own check: our words, so no quotes and no other mouth.
  if (err?.voice === 'console') return `The console could not do this: ${trimDot(said)}.`
  // Words from somewhere else entirely: quoted, and with no claim about who
  // said them.
  return `The console could not do this: \u201c${trimDot(said)}\u201d.`
}
