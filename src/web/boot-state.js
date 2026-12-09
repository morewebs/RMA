// Pure state model for the web console's initial loading screen.
//
// Keeps the full-window boot flow continuous from `web-main.jsx` (restoring the
// browser session) into `WebShell.jsx` (loading the unified RMA workspace).
// Account mode treats the console as one place for all machines, chats, and
// teams, so an offline computer never blocks entering the workspace. Per-device
// framing ("Connecting to <computer>") is reserved for single-device links such
// as QR-paired phone sessions or explicit dashboard device launches.

export const SLOW_BOOT_MS = 6000

function cleanName(value) {
  return typeof value === 'string' && value.trim() ? value.trim() : null
}

function cleanError(value, fallback) {
  if (typeof value === 'string' && value.trim()) return value.trim()
  return fallback
}

/**
 * Resolves what the web console's boot screen should display right now.
 *
 * @returns {{
 *   screen: boolean,
 *   ready: boolean,
 *   tone: 'loading' | 'error' | 'ready',
 *   errorKind: 'account' | 'machine' | null,
 *   deviceScoped: boolean,
 *   machineName: string | null,
 *   heading: string,
 *   slowNote: string,
 *   detail: string | null,
 *   slow: boolean,
 *   canContinue: boolean,
 * }}
 */
export function resolveWebBootState({
  phase = 'shell',
  everReady = false,
  machineName = null,
  machineId = null,
  paired = false,
  pinnedMachine = false,
  devicesAnswered = false,
  capabilities = null,
  machineLoading = false,
  machineError = null,
  sessionsAnswered = false,
  summariesError = null,
  projectsAnswered = false,
  connection = null,
  slow = false,
} = {}) {
  const deviceScoped = Boolean(paired || pinnedMachine)
  const name = deviceScoped ? cleanName(machineName) : null

  if (everReady) {
    return {
      screen: false,
      ready: true,
      tone: 'ready',
      errorKind: null,
      deviceScoped,
      machineName: name,
      heading: '',
      slowNote: '',
      detail: null,
      slow: false,
      canContinue: false,
    }
  }

  if (phase === 'booting') {
    return {
      screen: true,
      ready: false,
      tone: 'loading',
      errorKind: null,
      deviceScoped,
      machineName: name,
      heading: name ? 'Connecting to' : 'Opening RMA',
      slowNote: deviceScoped
        ? 'Taking longer than usual? Your computer may be waking up.'
        : 'Taking longer than usual?',
      detail: null,
      slow: Boolean(slow),
      canContinue: false,
    }
  }

  // Account or peer link could not open before devices were loaded.
  if (connection?.state === 'error' && !devicesAnswered) {
    return {
      screen: true,
      ready: false,
      tone: 'error',
      errorKind: 'account',
      deviceScoped,
      machineName: name,
      heading: deviceScoped
        ? name
          ? 'Could not reach'
          : 'Could not reach this computer'
        : 'Could not connect to RMA',
      slowNote: '',
      detail: cleanError(
        connection.error,
        'Check your internet connection and try again.',
      ),
      slow: false,
      canContinue: false,
    }
  }

  // Only per-device connections (QR pairing or a single pinned dashboard
  // machine) block entry when that specific computer cannot be reached. In the
  // unified console, an unreachable computer still lets the workspace open.
  if (deviceScoped && machineId && !machineLoading && machineError) {
    return {
      screen: true,
      ready: false,
      tone: 'error',
      errorKind: 'machine',
      deviceScoped: true,
      machineName: name,
      heading: name ? 'Could not reach' : 'Could not reach this computer',
      slowNote: '',
      detail: cleanError(
        machineError,
        'Check that this computer is online, then try again.',
      ),
      slow: false,
      canContinue: false,
    }
  }

  const machineSettled = machineId
    ? !machineLoading &&
      (Boolean(capabilities) || (!deviceScoped && Boolean(machineError)))
    : devicesAnswered
  const projectsSettled =
    !machineId || (!deviceScoped && Boolean(machineError))
      ? devicesAnswered
      : projectsAnswered
  // Once the machine probe has settled, a failed chat-summary poll does not
  // hold the loading screen while background polling retries.
  const chatsSettled =
    sessionsAnswered || (machineSettled && Boolean(summariesError))

  if (devicesAnswered && machineSettled && projectsSettled && chatsSettled) {
    return {
      screen: false,
      ready: true,
      tone: 'ready',
      errorKind: null,
      deviceScoped,
      machineName: name,
      heading: '',
      slowNote: '',
      detail: null,
      slow: false,
      canContinue: false,
    }
  }

  return {
    screen: true,
    ready: false,
    tone: 'loading',
    errorKind: null,
    deviceScoped,
    machineName: name,
    heading: name ? 'Connecting to' : 'Opening RMA',
    slowNote: deviceScoped
      ? 'Taking longer than usual? Your computer may be waking up.'
      : 'Taking longer than usual?',
    detail: null,
    slow: Boolean(slow),
    canContinue: Boolean(slow && (deviceScoped ? machineSettled : true)),
  }
}
