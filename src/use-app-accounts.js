import { useEffect, useState } from 'react'
import { CATALOG_RETRY_MS } from './catalog-read.js'
import { accountScope, accountSupport, savedAccountChoice } from './app-accounts.js'

// A machine that refused will refuse again; any other failure may pass.
const passing = ({ status }) =>
  typeof status !== 'number' || status < 400 || status >= 500 || status === 408 || status === 429

/** `known` is a list read a moment ago, shown until this one has answered. */
export function useAppAccounts(apiFor, deviceId, appId, { signInRevision = 0, keepListWhileRefreshing = false, known = null } = {}) {
  const [revision, setRevision] = useState(0)
  const [result, setResult] = useState(null)
  const key = accountScope(deviceId, appId)

  useEffect(() => {
    if (!appId) return
    const controller = new AbortController()
    const { signal } = controller
    let timer = null
    const read = (attempt) => apiFor(deviceId).appAccounts(appId, signal).then((response) => {
      if (!Array.isArray(response?.accounts)) throw new Error('The machine did not return its App accounts.')
      if (!signal.aborted) setResult({ key, revision, signInRevision, accounts: response.accounts, actions: response.actions })
    }).catch((error) => {
      if (signal.aborted) return
      setResult({ key, revision, signInRevision, error })
      if (passing(error)) {
        timer = setTimeout(read, CATALOG_RETRY_MS[Math.min(attempt, CATALOG_RETRY_MS.length - 1)], attempt + 1)
      }
    })
    read(0)
    return () => {
      controller.abort()
      clearTimeout(timer)
    }
  }, [apiFor, deviceId, appId, key, revision, signInRevision])

  const scoped = !appId ? null : result?.key === key ? result : known ? { ...known, revision: null } : null
  const current = scoped?.revision === revision && scoped.signInRevision === signInRevision ? scoped : null
  // Keep the manager's scroll position through a save or sign-in refresh.
  // Account pickers still wait for the fresh list before offering a choice.
  const shown = current?.accounts ? current : !current && keepListWhileRefreshing ? scoped : null
  const accounts = shown?.accounts ?? null
  // Reads the list again behind the one on screen, for a failure that may mean
  // an account was signed out meanwhile. Nothing goes back to loading, so what
  // follows from the list only changes where the list did.
  const recheck = () => apiFor(deviceId).appAccounts(appId).then((response) => {
    if (!Array.isArray(response?.accounts)) return
    setResult((previous) => (previous === current && previous?.accounts
      ? { ...previous, accounts: response.accounts, actions: response.actions }
      : previous))
  }).catch(() => {})
  return {
    accounts: accounts ?? [],
    // An older machine names none, and only renames and disconnects.
    actions: Array.isArray(shown?.actions) ? shown.actions : [],
    error: current?.error ?? null,
    loading: Boolean(appId && !current && !accounts),
    refresh: () => setRevision((previous) => previous + 1),
    recheck,
  }
}

/**
 * What the machine that runs something can do, `capabilities` being this
 * one's. Null until another machine answered; this one never stands in for it.
 */
export function useDeviceCapabilities({ capabilities, capabilitiesFor, lastCapabilities, deviceId = null }) {
  const [remote, setRemote] = useState(null)
  useEffect(() => {
    if (!deviceId || !capabilitiesFor) return
    let cancelled = false
    capabilitiesFor(deviceId).then((caps) => {
      if (!cancelled) setRemote({ deviceId, caps })
    }).catch(() => {})
    return () => { cancelled = true }
  }, [capabilitiesFor, deviceId])
  if (!deviceId) return capabilities ?? null
  return (remote?.deviceId === deviceId ? remote.caps : lastCapabilities?.(deviceId)) ?? null
}

/**
 * The account choice of a setting that names an App on a machine: a bot or an
 * automation. Null while there is nothing to choose. A machine that does not
 * know the choice would ignore it and use the existing sign-in, so there only
 * an account saved earlier is shown.
 */
export function useSavedAccountChoice({ apiFor, capabilities, capabilitiesFor, deviceId = null, appId, savedId = null, planHere = false }) {
  const caps = useDeviceCapabilities({ capabilities, capabilitiesFor, deviceId })
  const row = caps?.harnesses?.find((app) => app.id === appId)
  const support = accountSupport(row)
  const offered = Boolean(apiFor && caps?.app_account_choice === true && support.supported)
  const list = useAppAccounts(apiFor, deviceId, offered ? appId : null, { keepListWhileRefreshing: true })
  const known = offered && !list.loading && !list.error
  return savedAccountChoice(known ? list.accounts : null, savedId, {
    planHere,
    // Only Codex has them, and another device's list leaves them out.
    plansHidden: !planHere && appId === 'codex',
    refused: !appId || !caps || !apiFor || offered ? null
      : support.reason ?? 'This App can’t use added accounts on this machine.',
    failed: Boolean(offered && list.error),
  })
}
