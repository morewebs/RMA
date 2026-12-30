import { errorCopy } from './error-copy.js'

const EXISTING = 'existing'
export const CHATGPT_PLAN = 'chatgpt_plan'
export const CHATGPT_USAGE_URL = 'https://chatgpt.com/settings/usage'

export const NO_ACCOUNT_LIMITS = 'This App doesn’t report limits for added accounts.'

const SIGN_INS = new Set(['codex', 'page', 'paste', 'own_page', 'key'])
const NO_ACCOUNTS = Object.freeze({
  supported: false, caution: null, reason: null, signIn: null, key: null, identityChecked: true, models: false, usage: false,
})

const words = (value) => (typeof value === 'string' && value.trim() ? value.trim() : null)

/** A refusal shown at the field it is about. The machine's own full sentence needs no
 *  quotes or lead-in there; anything else gets the usual wording. */
export function accountFieldError(err) {
  const said = words(err?.message)
  return (err?.status === 409 || err?.status === 400) && said && /^[A-Z].*\.$/.test(said) ? said : errorCopy(err)
}

/** What one App on one machine can do with accounts of its own. */
export function accountSupport(row) {
  const told = row?.app_accounts
  if (!told || typeof told !== 'object') {
    // Machines from before every App could have accounts say it for Codex alone.
    return row?.id === 'codex' && row.app_accounts_supported === true
      ? { ...NO_ACCOUNTS, supported: true, signIn: 'codex', usage: true }
      : NO_ACCOUNTS
  }
  const support = {
    supported: told.supported === true,
    caution: words(told.caution),
    reason: words(told.reason),
    signIn: told.sign_in ?? null,
    key: null,
    identityChecked: told.identity_checked === true,
    models: told.models === true,
    usage: told.usage === true,
    // `pending` until the App was asked, `unanswered` when it said nothing.
    ...(told.check === 'pending' || told.check === 'unanswered' ? { check: told.check } : null),
  }
  if (support.signIn === 'key') {
    support.key = {
      label: words(told.key?.label) ?? 'API key',
      helpUrl: words(told.key?.help_url),
      extra: words(told.key?.extra?.label)
        ? { label: words(told.key.extra.label), required: told.key.extra.required === true }
        : null,
    }
  }
  // A sign-in this console cannot finish is not offered.
  if (support.supported && !SIGN_INS.has(support.signIn)) {
    return { ...support, supported: false, reason: 'Update RMA on this device to add accounts for this App.' }
  }
  return support
}

/**
 * What the person should know before an added account signs in.
 * `identityKnown` is what the machine says about this account; one that says
 * nothing goes by its App.
 */
export function signInNotes(support, { newAccount = false, identityKnown } = {}) {
  return [
    support.caution,
    !newAccount && !(identityKnown ?? support.identityChecked)
      ? 'RMA can’t check that this is the same account. Sign in to the one its chats have been using.'
      : null,
  ].filter(Boolean)
}

/** What to say once a key is saved. Not every App can be asked about one. */
export function savedKeyWords(appName, support, account) {
  return account?.identity_known ?? support.identityChecked
    ? { title: `Signed in to ${appName}`, description: 'The key is saved on this computer. You can return to RMA.' }
    : { title: 'Key saved', description: `RMA can’t check this key. The first chat on this account will show whether ${appName} takes it.` }
}

/** Whether a key typed in this window would reach its own machine only. */
export function keysStayHere({ web = false, phone = false, deviceId = null, thisDevice = null }) {
  return !web && !phone && (deviceId == null || deviceId === thisDevice)
}

/**
 * Where the account a chat is bound to stands. `accountId` is the chat's own
 * binding, so nothing here ever answers with another account.
 */
export function chatAccountState({ accountId, support = null, accounts = [], loading = false, error = null, readable = true }) {
  if (!accountId) return { state: 'none', account: null }
  if (!readable) return { state: 'unread', account: null }
  if (support && !support.supported) return { state: 'unsupported', account: null, reason: support.reason }
  if (loading) return { state: 'checking', account: null }
  if (error) return { state: 'unread', account: null, error }
  const account = accounts.find((entry) => entry.id === accountId) ?? null
  if (!account) return { state: 'missing', account: null }
  return { state: account.status === 'ready' ? 'ready' : 'signed_out', account }
}

/** What every list calls the login the App already has, beside the added accounts. */
export const OWN_SIGN_IN = 'Main account'

/** The name a chat's header gives its account, or null on the existing sign-in. */
export function chatAccountName({ state, account }) {
  if (state === 'none' || state === 'checking') return null
  return account?.label ?? (state === 'missing' ? 'Deleted account' : 'Added account')
}

/**
 * What choosing App `id` in a chat's menu does, given the App that is running
 * and the one that takes the next message: `close`, `back` to the running App,
 * `switch`, or `ask` which account goes on. `rechosen` is the App already
 * waiting, whose pick is only changed by another account.
 */
export function appPick(id, { chatApp, nextApp = null, accounts = false }) {
  const waiting = nextApp && nextApp.harness !== chatApp ? nextApp.harness : null
  if (id === (waiting ?? chatApp)) return waiting && accounts ? { act: 'ask', rechosen: true } : { act: 'close' }
  if (id === chatApp) return { act: 'back' }
  return { act: accounts ? 'ask' : 'switch', rechosen: false }
}

/** What stops the next message of a chat, and the one way on. */
export function chatAccountNotice({ state, account, reason }, appName) {
  if (state === 'signed_out') {
    return { before: '', name: account.label, after: ' is signed out. Reconnect it to go on with this chat.', action: 'reconnect' }
  }
  if (state === 'missing') {
    return { before: `The ${appName} account this chat used is no longer on this machine.`, name: null, after: '', action: 'new_chat' }
  }
  if (state === 'unsupported') {
    return { before: reason ?? `${appName} can’t use added accounts on this machine.`, name: null, after: '', action: 'new_chat' }
  }
  return null
}

/**
 * The choices for an account kept in a setting (a bot, an automation, an App
 * switch). Null when there is nothing to choose: the App has no added account
 * and none is saved. `accounts` is null while the list cannot be read. A saved
 * account that is gone or signed out stays the choice and says so, and is never
 * swapped for another. `refused` is why this App cannot use accounts on the
 * machine, `failed` that its list did not load. `lost` means that nothing can
 * run on the saved account, so another choice is due before it is saved.
 */
export function savedAccountChoice(accounts, savedId, { planHere = false, plansHidden = false, refused = null, failed = false } = {}) {
  const offered = (accounts ?? []).filter((account) => planHere || account.auth_kind !== CHATGPT_PLAN)
  if (!offered.length && !savedId) return null
  const items = [
    { id: EXISTING, name: OWN_SIGN_IN },
    ...offered.map((account) => ({
      id: account.id,
      name: account.label,
      veiled: true,
      ...(account.auth_kind === CHATGPT_PLAN ? { plan: true } : {}),
      ...(account.status === 'ready' ? {} : { detail: 'Needs sign-in', disabled: account.id !== savedId }),
    })),
  ]
  const saved = savedId ? items.find((item) => item.id === savedId) : items[0]
  if (saved) {
    return {
      items, selected: saved, lost: false,
      problem: saved.detail ? 'This account is signed out. Reconnect it in Apps, or choose another one.' : null,
    }
  }
  const gone = Boolean(accounts || refused)
  const selected = { id: savedId, name: gone ? 'Unavailable account' : 'Added account', disabled: true }
  return {
    items: [...items, selected], selected,
    lost: gone && !(accounts && plansHidden),
    problem: refused ? `${refused} Choose another sign-in.`
      : accounts
        ? plansHidden
          ? 'This account isn’t on this machine, or is a ChatGPT plan, which is chosen only there. Choose another one if it is gone.'
          : 'This account isn’t on this machine. Choose another one.'
        : failed ? 'Couldn’t check this account. It stays the choice.' : null,
  }
}

/**
 * The account a new chat should run on: the one a setup asked for, else the one
 * last chosen for this App and machine. `lost` says why it cannot be: its App is
 * not there (`app`), it is on another machine (`machine`), or the App cannot use
 * accounts there (`unsupported`). Nothing takes its place until the person
 * chooses. Whether an account that is not lost still exists is for the
 * machine's list to say (`accountChoice`).
 */
export function wantedAccount({ asked = null, chosenId = null, app = null, apps = [], supported = false, target = null, thisDevice = null }) {
  if (asked && app && (asked.harness === app || !apps.includes(asked.harness))) {
    const lost = asked.harness !== app ? 'app'
      : !setupAccountFits(asked, { harness: app, target, thisDevice }) ? 'machine'
        : supported ? null : 'unsupported'
    return { id: asked.id, from: 'setup', lost }
  }
  return { id: chosenId, from: 'choice', lost: app && pickedAccountId(chosenId) && !supported ? 'unsupported' : null }
}

/** Why a wanted account is not the choice, in the one line there is for it. */
export function wantedAccountWords(wanted, { account = null, appName, where = 'this computer' }) {
  const whose = wanted.from === 'setup' ? 'this setup’s' : 'your last'
  const start = wanted.from === 'setup' ? 'This setup’s' : 'Your last'
  const says = (text, name = null) => ({ name, text })
  if (wanted.lost === 'app') return says(`This setup’s account is for an App that isn’t on ${where}`)
  if (wanted.lost === 'unsupported') return says(`${appName} can’t use ${whose} account on ${where}`)
  if (!wanted.lost && !pickedAccountId(wanted.id)) return says('The main account is signed out')
  if (!wanted.lost && account) return says(account.status === 'ready' ? ' can’t be used from here' : ' is signed out', account.label)
  return says(`${start} ${appName} account isn’t on ${where}`)
}

/** The wanted account when all that is wrong with it is that it is signed out. */
export function signedOutAccount(wanted, { blocked, accounts }) {
  if (!blocked || wanted.lost) return null
  return accounts.find((account) => account.id === wanted.id && account.status !== 'ready') ?? null
}

export const BORROWED_MODELS = 'This list comes from the main account. This account may not have every model in it.'

/**
 * The models to offer for an account, and whether they are its own. Where the
 * App or its machine cannot list them for one account, the list is the one of
 * the existing sign-in and `borrowed` says so: it may be shown with
 * BORROWED_MODELS, and never decides a model. A ChatGPT plan borrows nothing.
 */
export async function accountModels({ accountId, support, plan = false, own, existing }) {
  if (!accountId) return { models: (await existing()) ?? [], borrowed: false }
  if (plan || support?.models) {
    try {
      return { models: (await own()) ?? [], borrowed: false }
    } catch (error) {
      // A machine from before other devices could ask refuses the question.
      if (plan || ![403, 404, 405].includes(error?.status)) throw error
    }
  }
  return { models: (await existing()) ?? [], borrowed: true }
}

/** The account ID a picker's row stands for. The existing sign-in has none. */
export const pickedAccountId = (id) => (id && id !== EXISTING ? id : null)

export function codexSignInChoices(methods, { browserHere, named, newAccount, authKind, allowNamedAccounts }) {
  const advertised = Array.isArray(methods) ? methods : []
  const plan = browserHere && advertised.includes(CHATGPT_PLAN)
  if (authKind === CHATGPT_PLAN) return plan && named ? [CHATGPT_PLAN] : []
  return [
    ...(browserHere && advertised.includes('browser_oauth') ? ['browser_oauth'] : []),
    ...(advertised.includes('device_code') ? ['device_code'] : []),
    ...(plan && (named ? newAccount : allowNamedAccounts) ? [CHATGPT_PLAN] : []),
  ]
}

export async function createNamedAppAccount(api, appId, label) {
  const answer = await api.createAppAccount(appId, label)
  const created = answer?.result ?? answer
  if (!created?.id) throw new Error('This machine did not return the new account.')
  return created
}

/** A free name for one more account, so that adding never stops to ask for one. */
export function nextAccountName(accounts, appName) {
  const names = new Set((accounts ?? []).map((account) => account.label))
  let n = 2
  while (names.has(`${appName} ${n}`)) n += 1
  return `${appName} ${n}`
}

/**
 * What "Add" offers for one App, the only place that asks. `methods` are the
 * machine's Codex sign-ins, `here` says that this window runs on the machine,
 * `keysHere` that a key typed in it stays there, and `server` that a server can
 * be added from it. An `account` row names how it signs in, where there is a
 * choice.
 */
export function addAccountItems(app, { support, methods = null, here = false, keysHere = true, server = false }) {
  const items = []
  if (support?.supported && support.signIn === 'codex') {
    const choices = codexSignInChoices(methods, { browserHere: here, named: false, newAccount: true, allowNamedAccounts: true })
    if (!choices.length) items.push({ id: 'account', name: 'ChatGPT account' })
    if (choices.includes('browser_oauth')) items.push({ id: 'account:browser_oauth', name: 'ChatGPT account', detail: 'Opens your browser' })
    if (choices.includes('device_code')) items.push({ id: 'account:device_code', name: 'ChatGPT account with a code', detail: 'Works from any browser' })
    if (choices.includes(CHATGPT_PLAN)) items.push({ id: `account:${CHATGPT_PLAN}`, name: 'ChatGPT plan through RMA', detail: 'Use counts as RMA in ChatGPT' })
  } else if (support?.supported && support.signIn === 'key') {
    if (keysHere) items.push({ id: 'account', name: `${app.name} key` })
  } else if (support?.supported) {
    items.push(app.nativeSettings
      ? { id: 'account', name: 'Separate account', detail: 'Its own sign-in, beside the main one' }
      : { id: 'account', name: `${app.name} account` })
  }
  if (server) items.push({ id: 'server', name: 'Your own server', detail: 'Ollama, LM Studio or any address' })
  return items
}

/**
 * What the Add button says. A server alone is named on it: the button then goes
 * straight to the server form, which nobody expects of a plain "Add".
 */
export function addButton(app, items, { pending = false } = {}) {
  if (pending) return { text: 'Add', label: `Checking ${app.name}` }
  if (items.length === 1 && items[0].id === 'server') return { text: 'Add server', label: 'Add your own server' }
  return { text: 'Add', label: items.length === 1 ? `Add ${items[0].name}` : `Add to ${app.name}` }
}

/**
 * What is left of an account whose first sign-in has ended: `ready`, or it is
 * taken away again, so that giving up leaves nothing behind.
 */
export async function settleNewAccount(api, appId, accountId) {
  const answer = await api.appAccounts(appId)
  const account = answer?.accounts?.find((entry) => entry.id === accountId)
  if (!account) return { ready: false }
  if (account.status === 'ready') return { ready: true }
  if (answer.actions?.includes('delete')) await api.removeAppAccount(appId, accountId)
  return { ready: false }
}

/** The list with one account moved before the row now at `index`. */
export function moveAccount(ids, id, index) {
  const from = ids.indexOf(id)
  if (from < 0) return ids
  const next = ids.filter((other) => other !== id)
  next.splice(index > from ? index - 1 : index, 0, id)
  return next
}

/** Accounts in a chosen order. One the order does not know goes last. */
export function arrangeAccounts(accounts, ids) {
  if (!ids) return accounts
  const place = (account) => {
    const at = ids.indexOf(account.id)
    return at < 0 ? ids.length : at
  }
  return [...accounts].sort((a, b) => place(a) - place(b))
}

export function accountScope(deviceId, appId) {
  return JSON.stringify([deviceId ?? null, appId])
}

/** The account a saved setup or another chat's setup names, with its machine. */
export function setupAccount(setup) {
  return setup?.appAccountId && setup.harness
    ? { harness: setup.harness, id: setup.appAccountId, device: setup.target ?? null }
    : null
}

/** Whether that account is the one to ask for here. `null` is this computer. */
export function setupAccountFits(account, { harness, target = null, thisDevice = null }) {
  return Boolean(account) && account.harness === harness
    && (account.device ?? thisDevice) === (target ?? thisDevice)
}

export function rememberedAppAccount(scope) {
  try {
    return localStorage.getItem(`openremote.app-account.${scope}`)
  } catch {
    return null
  }
}

export function rememberAppAccount(scope, accountId) {
  try {
    localStorage.setItem(`openremote.app-account.${scope}`, accountId)
  } catch {
    // The choice remains available in the current composer.
  }
}

/** `lost`: the account asked for cannot be used here, so nothing is chosen. */
export function accountChoice(accounts, preferred, existingReady, { lost = false } = {}) {
  const ready = accounts.filter((account) => account.status === 'ready')
  const choices = existingReady
    ? [{ id: EXISTING, label: OWN_SIGN_IN, status: 'ready' }, ...ready]
    : ready
  const selected = lost ? null
    : preferred
      ? choices.find((account) => account.id === preferred) ?? null
      : choices[0] ?? null
  return {
    choices,
    selected,
    blocked: lost || Boolean(preferred && !selected),
    accountId: selected && selected.id !== EXISTING ? selected.id : null,
  }
}

/** Whether New chat asks for an account: only where there is a choice, or a problem to say. */
export const asksForAccountChoice = ({ choices, blocked }) => blocked || choices.length > 1

// One modal owns one run. Cancelling during the start waits for that run's
// ID, so it cannot stop a login opened by another controller.
export function relayAppAccountSignIn(api, appId, accountId, onBeat = () => {}, { method } = {}) {
  const controller = new AbortController()
  const { signal } = controller
  let runId = null
  let finished = false
  let stopRequest = null
  const stop = async () => {
    if (finished || !runId) return
    stopRequest ??= api.stopAppAccountSignIn(appId, accountId, runId).catch((error) => {
      stopRequest = null
      throw error
    })
    await stopRequest
  }
  const promise = (async () => {
    // An effect that React immediately cleans up must not send an extra login.
    await Promise.resolve()
    if (signal.aborted) return
    const start = await api.startAppAccountSignIn(appId, accountId, { method })
    let view = start?.result ?? start
    runId = view?.run_id
    if (!runId) throw new Error('The machine did not start an account sign-in.')
    let misses = 0
    while (true) {
      if (signal.aborted) {
        if (!view.done) await stop().catch(() => {})
        return
      }
      onBeat(view)
      if (view.done) {
        finished = true
        return view
      }
      await new Promise((resolve) => setTimeout(resolve, 800))
      if (signal.aborted) return
      try {
        const next = await api.appAccountSignInView(appId, accountId, runId, signal)
        if (next?.run_id !== runId) throw new Error('The machine did not return this sign-in.')
        view = next
        misses = 0
      } catch (error) {
        if (signal.aborted) return
        misses += 1
        if (misses >= 5) throw error
      }
    }
  })()
  return {
    promise,
    stop,
    async input(line) {
      if (finished || !runId) throw new Error('This sign-in is not waiting for a code.')
      await api.feedAppAccountSignIn(appId, accountId, runId, line)
    },
    cancel() {
      controller.abort()
      stop().catch(() => {})
    },
  }
}
