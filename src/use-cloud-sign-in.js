// Starting and cancelling the Cloud sign-in from a page's own button: the
// browser handoff, and the link to copy when no browser could be opened.
// The daemon's poll moves `cloud.state` along after that.

import { useState } from 'react'
import { useConsole } from './state/console.jsx'
import { cloudAlert, signingInFrom } from './cloud.js'
import { errorCopy } from './error-copy.js'

export function useCloudSignIn() {
  const { cloud, connection, signInCloud, cancelCloudSignIn } = useConsole()
  const [link, setLink] = useState(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  const [since, setSince] = useState(null)
  const signingIn = signingInFrom(cloud, since)

  const start = async () => {
    setBusy(true)
    setError(null)
    try {
      const started = await signInCloud()
      // No browser could be opened from here: hand over the link instead.
      setSince(started?.sign_in_revision ?? null)
      setLink(started?.opened ? null : started?.authorize_url ?? null)
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setBusy(false)
    }
  }

  const cancel = async () => {
    setLink(null)
    setSince(null)
    try {
      await cancelCloudSignIn()
    } catch {
      /* the poll settles it */
    }
  }

  return {
    cloud,
    signingIn,
    busy,
    // The daemon has to be connected before it can open a sign-in page.
    ready: connection.state === 'connected',
    again: cloud?.state === 'revoked' || cloud?.state === 'relink',
    link: signingIn ? link : null,
    // A failed click answers with the daemon's own sentence, unless the page
    // already says it in `body`.
    alertFor: (body) => cloudAlert({ clickError: error, cloud, body, signingIn }),
    start,
    cancel,
  }
}
