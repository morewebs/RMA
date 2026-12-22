// When What's new may appear. It waits for the app to come up, then asks every
// few seconds for a quiet moment, and gives up for this launch if none comes.

export const FIRST_TRY_MS = 8000
export const RETRY_MS = 5000
export const MAX_TRIES = 24

export function startWhatsNew({ quiet, show, setTimer = setTimeout, clearTimer = clearTimeout }) {
  let tries = 0
  let timer = setTimer(attempt, FIRST_TRY_MS)
  function attempt() {
    tries += 1
    if (quiet()) show()
    else if (tries < MAX_TRIES) timer = setTimer(attempt, RETRY_MS)
  }
  return () => clearTimer(timer)
}
