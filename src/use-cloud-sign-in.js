// Starting and cancelling the Cloud sign-in from a page's own button: the
// page to open, and the link to copy into another browser. The daemon's poll
// moves `cloud.state` along after that.

import { useState } from 'react'
import { useConsole } from './state/console.jsx'
import { cloudAlert, signingInFrom } from './cloud.js'
import { copySignInLink, signInGuidance } from './cloud-sign-in.js'
import { errorCopy } from './error-copy.js'
import { isMobile, openExternal } from './platform.js'

export function useCloudSignIn() {
  const { cloud, connection, signInCloud, cancelCloudSignIn } = useConsole()
  // { link, status: 'ready' | 'opened' | 'blocked' | 'copied' | 'uncopied' }
  const [page, setPage] = useState(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  const [since, setSince] = useState(null)
  const signingIn = signingInFrom(cloud, since)
  const current = signingIn ? page : null

  const run = async (work) => {
    setBusy(true)
    setError(null)
    try {
      await work()
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setBusy(false)
    }
  }

  const begin = async (options) => {
    const started = await signInCloud(options)
    setSince(started?.sign_in_revision ?? null)
    const link = started?.authorize_url ?? null
    const next = { link, status: started?.opened ? 'opened' : started?.blocked ? 'blocked' : 'ready' }
    setPage(next)
    return next
  }

  const start = () => run(() => begin())

  // A sign-in another view started has no link here, so these ask for a new one.
  const open = () => run(async () => {
    const { link } = current?.link ? current : await begin({ open: false })
    let opened = false
    try {
      opened = Boolean(link) && await openExternal(link, { signIn: true })
    } catch {
      // The same link can still be copied.
    }
    setPage({ link, status: opened ? 'opened' : 'blocked' })
  })

  const copy = () => run(async () => {
    const { link } = current?.link ? current : await begin({ open: false })
    const copied = Boolean(link) && await copySignInLink(link, navigator.clipboard)
    setPage({ link, status: copied ? 'copied' : 'uncopied' })
  })

  const cancel = async () => {
    setPage(null)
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
    // The daemon has to be connected before it can start a sign-in.
    ready: connection.state === 'connected',
    again: cloud?.state === 'revoked' || cloud?.state === 'relink',
    // What to do with the page, until it is open in a browser.
    guidance: signingIn ? signInGuidance(current?.status, isMobile) : null,
    copied: current?.status === 'copied',
    // Shown only where the clipboard refused it, to select by hand.
    link: current?.status === 'uncopied' ? current.link : null,
    // A failed click answers with the daemon's own sentence, unless the page
    // already says it in `body`.
    alertFor: (body, other = null) => cloudAlert({ clickError: other ?? error, cloud, body, signingIn }),
    start,
    open,
    copy,
    cancel,
  }
}
