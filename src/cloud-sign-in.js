// The daemon already created the pending authorization. A browser failure
// cannot undo it, but the same link can still be opened by hand.
export async function finishSignInHandoff(started, openPage) {
  if (!openPage || !started?.authorize_url) return started
  let opened = false
  try {
    opened = await openPage(started.authorize_url, { signIn: true })
  } catch {
    // The sign-in surfaces show the link instead.
  }
  return { ...started, opened }
}

/** What to do with the sign-in page, or nothing once it is open. */
export function signInGuidance(status, phone = false) {
  switch (status) {
    case 'opened':
      return null
    case 'copied':
      return phone
        ? 'Link copied. Open it in a browser on this phone.'
        : 'Link copied. Paste it into the browser you want to use on this computer.'
    case 'uncopied':
      return 'The link could not be copied. Select it below and copy it by hand.'
    case 'blocked':
      return 'The sign-in page did not open. Try again, or copy the link.'
    default:
      // A phone's page opens with the press that starts the sign-in.
      return phone ? null : 'Open the sign-in page in your browser, or copy the link into another browser on this computer.'
  }
}

export async function copySignInLink(link, clipboard) {
  try {
    if (!clipboard?.writeText) return false
    await clipboard.writeText(link)
    return true
  } catch {
    return false
  }
}
