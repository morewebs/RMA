// The harness manager's row model. Capabilities say what the daemon
// found on this machine; the machine's install specs say what it can
// install, each through its owner's own installer - every harness, on
// every desktop platform the owners ship for. The install command stays
// the daemon's business: a missing row is its name, its status, and an
// Install button.

import { accountSupport } from './app-accounts.js'
import { harnessLabel, nativeAcp } from './harness-names.js'

// The harnesses whose own login command or OAuth flow the daemon can drive -
// the rest sign in through their own setup.
export const SIGNIN_HARNESSES = new Set(['claude', 'codex', 'grok', 'pi', 'opencode', 'freehand', 'muse'])
export const CHATGPT_SIGNIN_HARNESSES = new Set(['pi', 'opencode', 'freehand'])
export const NATIVE_SETTINGS_HARNESSES = new Set(['pi', 'opencode', 'freehand'])

// A harness a picker offers: installed, and its built-in plugin on
// (Plugins). One turned off keeps its chats; it just isn't offered.
export const pickable = (h) => Boolean(h.available) && h.enabled !== false

// The control words the Apps row states, in the console's own vocabulary.
const HONORS = [
  ['effort', 'Effort'],
  ['fast', 'Fast'],
  ['mcp', 'MCP'],
  ['plugins', 'Plugins'],
  ['tools', 'Browser tools'],
  ['attachments', 'Attachments'],
]

/**
 * What one harness honors, as words the manager prints. Null when the daemon
 * did not send the object (an older build): unknown is not "none", and a row
 * must not call a capability off on no evidence.
 */
export function capabilityWords(row) {
  const honors = row?.honors
  if (!honors || typeof honors !== 'object') return null
  return HONORS.map(([key, label]) => ({ key, label, on: honors[key] === true }))
}

// The response includes the device requested, even though its machine ID is
// local to the daemon. Switching devices must hide another daemon's response.
export function appsInventoryFor(inventory, deviceId, online) {
  return online && inventory?.deviceId === deviceId ? inventory : null
}

export function selectedApp(rows, appId) {
  return rows.find((row) => row.id === appId) ?? rows.find((row) => row.installed) ?? rows[0]
}

const CODEX_NAMES = { desktop_app: 'ChatGPT app', cli: 'Codex CLI' }

/**
 * The Codexes to choose from on a machine that has the ChatGPT app, or null
 * where there is one Codex and nothing to choose. The CLI is always on the
 * list: one that is missing can be installed from it.
 */
export function codexChoice(harness) {
  const installs = harness?.codex_installs
  const found = (installs?.found ?? []).filter((install) => CODEX_NAMES[install.kind])
  const inUse = found.find((install) => install.in_use)?.kind
  if (!inUse) return null
  const items = found.map(({ kind, version, problem }) => ({
    id: kind,
    name: CODEX_NAMES[kind],
    detail: problem ?? (kind === 'desktop_app'
      ? version ? `${version}, updates with the app` : 'Updates with the app'
      : version ?? undefined),
    disabled: Boolean(problem),
  }))
  if (!found.some((install) => install.kind === 'cli')) {
    items.push({ id: 'cli', name: CODEX_NAMES.cli, detail: 'Not installed. Choose it to install.', missing: true })
  }
  const chosen = installs.chosen ?? null
  const wanted = chosen && chosen !== inUse ? found.find((install) => install.kind === chosen) : null
  const why = !chosen || chosen === inUse ? null : !wanted ? 'isn’t installed' : wanted.problem ? 'can’t run' : null
  return {
    inUse,
    source: CODEX_NAMES[inUse],
    chosen,
    items,
    note: why && `The ${CODEX_NAMES[chosen]} you chose ${why}, so RMA uses the ${CODEX_NAMES[inUse]}.`,
  }
}

// One row per harness the daemon knows, always: the manager is the
// inventory of all six, not just the installed ones. `installable` is
// null while the machines list hasn't answered yet - a missing row then
// stays quiet rather than claiming anything for the moment.
export function harnessRows(capabilities, installable) {
  const specById =
    installable == null ? null : new Map(installable.map((spec) => [spec.harness_id, spec]))
  return (capabilities?.harnesses ?? []).map((h) => {
    const name = harnessLabel(h)
    // The daemon's own reason a harness cannot be used - its CLI is not
    // found, or a plugin speaks a harness API this build does not. The row
    // shows that sentence where it would otherwise only say something is
    // missing, which would leave the person guessing what.
    const problem = typeof h.problem === 'string' && h.problem.trim() ? h.problem.trim() : null
    if (h.available) {
      // The daemon's own probe words: the version it read from the CLI
      // and the path it resolved - technical content, mono in the UI.
      const probe = [h.version, h.path].filter(Boolean).join(' · ') || null
      const signedOut = h.signed_in === false
      const relayable = signedOut && SIGNIN_HARNESSES.has(h.id)
      const chatGptSignIn = CHATGPT_SIGNIN_HARNESSES.has(h.id)
      const nativeSettings = NATIVE_SETTINGS_HARNESSES.has(h.id)
      const usingApiKey = h.using_api_key && h.signed_in !== true
      const needsProviderSetup = (h.id === 'kilo' || nativeAcp(h.id)) && h.signed_in == null
      const defaultSignin = usingApiKey ? 'Using API key' : signedOut ? 'Not signed in' : needsProviderSetup ? 'Installed' : 'Ready'
      const accounts = accountSupport(h)
      return {
        id: h.id,
        name,
        statusLabel: accounts.supported ? 'Installed' : defaultSignin,
        ready: (!signedOut && !needsProviderSetup) || usingApiKey,
        installed: true,
        version: h.version ?? null,
        latestVersion: h.latest_version ?? null,
        updateAvailable: h.update_available === true,
        updating: h.updating === true,
        updateCommand: h.update_command ?? null,
        canUpdate: Boolean(h.update_command),
        defaultSignin,
        canSignIn: relayable,
        signedOut,
        usingApiKey: Boolean(usingApiKey),
        chatGptSignIn,
        nativeSettings,
        providerSetup: h.id === 'kilo',
        terminalSetup: nativeAcp(h.id) && !h.signed_in ? (h.id === 'kiro' ? 'kiro-cli' : h.id) : null,
        // On or off where the App can suggest the next message, else null.
        suggestions: h.prompt_suggestions ?? null,
        // Which Codex it is, where there is more than one to choose from.
        codex: codexChoice(h),
        // A harness the daemon cannot sign in for says how its own sign-in works,
        // in the note slot the missing rows use: the row states a fault, and it used
        // to offer nothing at all beside it.
        detail: signedOut && !relayable ? `${name} signs in through its own setup, in a terminal.` : probe,
        detailKind: signedOut && !relayable ? 'note' : 'mono',
        accounts,
        action: accounts.supported ? 'accounts' : relayable ? 'signin' : 'none',
        caps: capabilityWords(h),
      }
    }
    const spec = specById?.get(h.id)
    if (spec) {
      return {
        id: h.id,
        name,
        statusLabel: spec.installing ? 'Installing…' : 'Not installed',
        ready: false,
        installing: spec.installing === true,
        installCommand: spec.command,
        detail: problem ?? (nativeAcp(h.id) ? spec.note ?? null : null),
        detailKind: 'note',
        // A harness that needs a runtime set up first waits for the
        // human's go-ahead; the daemon refuses it otherwise.
        action: spec.needs_runtime ? 'install-runtime' : 'install',
        caps: capabilityWords(h),
      }
    }
    return {
      id: h.id,
      name,
      statusLabel: 'Not installed',
      ready: false,
      detail: problem ?? (specById ? 'No installer for this platform.' : null),
      detailKind: 'note',
      action: 'none',
      caps: capabilityWords(h),
    }
  })
}

export function updateCount(rows) {
  return (rows ?? []).filter((row) => row.updateAvailable === true).length
}

export function selectedAppUpdate(harness, dismissedKeys = null, scopeKey = 'here') {
  if (!harness?.available || harness.update_available !== true) return null
  const latestVersion = typeof harness.latest_version === 'string' && harness.latest_version.trim()
    ? harness.latest_version.trim()
    : null
  const dismissKey = `${scopeKey}:${harness.id}:${latestVersion ?? 'latest'}`
  if (dismissedKeys?.has?.(dismissKey)) return null
  return {
    id: harness.id,
    name: harnessLabel(harness),
    version: typeof harness.version === 'string' && harness.version.trim() ? harness.version.trim() : null,
    latestVersion,
    updating: harness.updating === true,
    canUpdate: Boolean(harness.update_command),
    dismissKey,
  }
}
