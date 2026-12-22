// The rules of the Plans page: which button each plan shows, and how long a
// checkout is waited for. No page draws these yet: the service that lists
// plans and opens a checkout is not built.

export const POLL_MS = 3000
export const POLL_TRIES = 200
export const PAYMENT_HOSTS = Object.freeze(['checkout.stripe.com', 'billing.stripe.com'])

/**
 * 'soon' (disabled), 'choose', 'manage', 'current' ("Your plan") or null. A
 * complimentary plan counts as current for the plan it maps to, and has no
 * billing to manage.
 */
export function planButton(plan, { current = null, billing = false, comp = false } = {}) {
  if (!plan.available) return 'soon'
  const isCurrent = plan.id === current
  const manages = billing && !comp
  if (plan.id === 'free') return isCurrent ? 'current' : manages ? 'manage' : null
  if (isCurrent) return manages ? 'manage' : 'current'
  return 'choose'
}

/** A checkout or portal page is opened only over https on a known host. */
export function paymentUrlAllowed(value, hosts = PAYMENT_HOSTS) {
  try {
    const url = new URL(value)
    return url.protocol === 'https:' && !url.username && !url.password && !url.port && hosts.includes(url.hostname)
  } catch {
    return false
  }
}

/**
 * Asks every three seconds, up to 200 times, until `entitled()` answers yes.
 * The page calls the returned stop when it closes. A failed ask counts as one.
 */
export function waitForEntitlement({ entitled, done, setTimer = setTimeout, clearTimer = clearTimeout }) {
  let tries = 0
  let stopped = false
  let timer = setTimer(ask, POLL_MS)
  async function ask() {
    tries += 1
    let yes = false
    try {
      yes = await entitled()
    } catch {
      /* the next ask may answer */
    }
    if (stopped) return
    if (yes) done(true)
    else if (tries >= POLL_TRIES) done(false)
    else timer = setTimer(ask, POLL_MS)
  }
  return () => {
    stopped = true
    clearTimer(timer)
  }
}
