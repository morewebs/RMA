// What one App's line says about its sign-ins: the App's own, and the accounts added to it.

/**
 * `row` is the App's row, `accounts` the added ones, or null before they are
 * known. `signIn` is true when the App has no account that works.
 */
export function appLine(row, accounts) {
  const own = !row.signedOut || row.usingApiKey
  if (!row.accounts?.supported) return { text: own || !row.canSignIn ? row.statusLabel : '', signIn: !own && row.canSignIn }
  if (accounts == null) return { text: own && row.ready ? 'Ready' : '', signIn: false }
  if (accounts.length === 0) return { text: own ? (row.ready ? 'Ready' : row.defaultSignin) : row.canSignIn ? '' : row.defaultSignin, signIn: !own && row.canSignIn }
  const all = accounts.length + (own && row.ready ? 1 : 0)
  const out = accounts.filter((account) => account.status !== 'ready').length
  if (out === 0) return { text: `${all} ${all === 1 ? 'account' : 'accounts'}`, signIn: false }
  return { text: all === 1 ? 'Signed out' : `${out} of ${all} signed out`, signIn: false }
}
