import assert from 'node:assert/strict'
import test from 'node:test'
import { DaemonApi } from './api/daemon.js'
import {
  accountFieldError, addAccountItems, addButton, asksForAccountChoice, nextAccountName, settleNewAccount,
  CHATGPT_PLAN, accountChoice, signedOutAccount, accountModels, accountScope, accountSupport, appPick, arrangeAccounts, chatAccountName,
  chatAccountNotice, chatAccountState,
  codexSignInChoices, keysStayHere, moveAccount, pickedAccountId, relayAppAccountSignIn, savedAccountChoice, savedKeyWords,
  setupAccount, setupAccountFits, signInNotes, wantedAccount, wantedAccountWords,
} from './app-accounts.js'

test('ChatGPT plan sign-in requires local desktop capability and a new or existing plan account', () => {
  const legacy = ['browser_oauth', 'device_code']
  const methods = [...legacy, CHATGPT_PLAN]
  const local = { browserHere: true, allowNamedAccounts: true }
  assert.deepEqual(codexSignInChoices(legacy, local), legacy)
  assert.deepEqual(codexSignInChoices(methods, local), methods)
  assert.deepEqual(codexSignInChoices(methods, { ...local, allowNamedAccounts: false }), legacy)
  assert.deepEqual(codexSignInChoices(methods, { ...local, named: true }), legacy)
  assert.deepEqual(codexSignInChoices(methods, { ...local, named: true, newAccount: true }), methods)
  assert.deepEqual(codexSignInChoices(methods, { ...local, named: true, authKind: CHATGPT_PLAN }), [CHATGPT_PLAN])
  assert.deepEqual(codexSignInChoices(methods, { ...local, authKind: CHATGPT_PLAN }), [])
  assert.deepEqual(codexSignInChoices(methods, { named: true, authKind: CHATGPT_PLAN }), [])
  assert.deepEqual(codexSignInChoices(methods, { ...local, browserHere: false }), ['device_code'])
})
import { relayAppSignIn } from './app-signin.js'
import { chatFromSession } from './state/reducer.js'

test('an account moves to the gap it is dropped in, and only there', () => {
  const ids = ['a', 'b', 'c']
  assert.deepEqual(moveAccount(ids, 'a', 3), ['b', 'c', 'a'])
  assert.deepEqual(moveAccount(ids, 'c', 0), ['c', 'a', 'b'])
  assert.deepEqual(moveAccount(ids, 'a', 2), ['b', 'a', 'c'])
  // The gaps on either side of an account are where it already is.
  assert.deepEqual(moveAccount(ids, 'b', 1), ids)
  assert.deepEqual(moveAccount(ids, 'b', 2), ids)
  assert.deepEqual(moveAccount(ids, 'gone', 0), ids)
})

test('a chosen order keeps accounts it does not know, after the ones it does', () => {
  const accounts = [{ id: 'a' }, { id: 'new' }, { id: 'b' }]
  assert.equal(arrangeAccounts(accounts, null), accounts)
  assert.deepEqual(arrangeAccounts(accounts, ['b', 'gone', 'a']).map(({ id }) => id), ['b', 'a', 'new'])
})

test('named accounts require the guarded create route on the selected machine', async () => {
  const requests = []
  const api = new DaemonApi('http://127.0.0.1:9', 'local', '', async (url, options) => {
    requests.push({ url, body: JSON.parse(options.body) })
    return new Response('{}')
  })
  await api.createSession({ harness: 'codex', deviceId: 'machine-b', appAccountId: 'work' })
  await api.createSession({ harness: 'codex', deviceId: 'machine-a' })
  assert.match(requests[0].url, /\/sessions\/with-app-account$/)
  assert.equal(requests[0].body.app_account_id, 'work')
  assert.equal(requests[0].body.device_id, 'machine-b')
  assert.match(requests[1].url, /\/sessions$/)
  assert.equal(Object.hasOwn(requests[1].body, 'app_account_id'), false)
})

test('account mutations and sign-in runs stay scoped to the device, App and account', async () => {
  const requests = []
  const api = new DaemonApi('http://127.0.0.1:9', 'local', '/devices/machine-b', async (url, options) => {
    requests.push({ path: new URL(url).pathname, method: options.method, body: options.body && JSON.parse(options.body) })
    return new Response('{}')
  })
  const base = '/devices/machine-b/harnesses/codex/accounts'
  await api.appAccounts('codex')
  await api.createAppAccount('codex', 'Work')
  await api.updateAppAccount('codex', 'work', { disconnect: true })
  await api.startAppAccountSignIn('codex', 'work')
  await api.appAccountSignInView('codex', 'work', 'first')
  await api.stopAppAccountSignIn('codex', 'work', 'first')
  await api.reorderAppAccounts('codex', ['work', 'personal'])
  await api.removeAppAccount('codex', 'work')
  assert.deepEqual(requests.map(({ path, method }) => [path, method]), [
    [base, 'GET'],
    [base, 'POST'],
    [`${base}/work`, 'PATCH'],
    [`${base}/work/signin`, 'POST'],
    [`${base}/work/signin/first`, 'GET'],
    [`${base}/work/signin/first/stop`, 'POST'],
    [`${base}/order`, 'POST'],
    [`${base}/work/remove`, 'POST'],
  ])
  assert.equal(requests[1].body.label, 'Work')
  assert.equal(requests[2].body.disconnect, true)
  assert.deepEqual(requests[6].body.accounts, ['work', 'personal'])
})

test('Codex sign-in sends the chosen method, while older flows omit the field', async () => {
  const requests = []
  const api = new DaemonApi('http://127.0.0.1:9', 'local', '', async (url, options) => {
    requests.push({ path: new URL(url).pathname, body: JSON.parse(options.body) })
    return Response.json({ result: { run_id: 'work-run', done: { ok: true } } })
  })
  await relayAppAccountSignIn(api, 'codex', 'work', undefined, { method: 'browser_oauth' }).promise
  await relayAppSignIn(api, 'codex', { method: 'device_code' }).promise
  await relayAppSignIn(api, 'claude').promise
  await api.stopSignIn('codex', { runId: 'machine-run' })
  assert.deepEqual(requests.slice(0, 3).map(({ path, body }) => [path, body.method]), [
    ['/harnesses/codex/accounts/work/signin', 'browser_oauth'],
    ['/harnesses/codex/signin', 'device_code'],
    ['/harnesses/claude/signin', undefined],
  ])
  assert.ok(requests.every(({ body }) => body.request_id))
  assert.equal(Object.hasOwn(requests[2].body, 'method'), false)
  assert.equal(requests[3].path, '/harnesses/codex/signin/stop')
  assert.equal(requests[3].body.run_id, 'machine-run')
})

test('a stale account preference needs an explicit replacement', () => {
  const accounts = [
    { id: 'work', label: 'Work', status: 'disconnected' },
    { id: 'personal', label: 'Personal', status: 'ready' },
  ]
  assert.equal(accountChoice(accounts, 'work', true).blocked, true)
  assert.equal(accountChoice(accounts, 'removed', true).blocked, true)
  assert.equal(accountChoice(accounts, 'existing', true).selected.id, 'existing')
  assert.equal(accountChoice(accounts, null, false).selected.id, 'personal')
  assert.notEqual(accountScope('laptop', 'codex'), accountScope('desktop', 'codex'))
  assert.notEqual(accountScope('laptop', 'codex'), accountScope('laptop', 'claude'))
})

test('chat controls can recover the account saved on the executor', () => {
  const session = { id: 'chat', harness: 'codex', executor: 'machine-b', status: 'stopped' }
  assert.equal(chatFromSession({ ...session, app_account_id: 'work' }).appAccountId, 'work')
  assert.equal(chatFromSession(session).appAccountId, null)
})

test('closing during sign-in start stops only the run returned by that start', async () => {
  let finishStart
  const calls = []
  const api = {
    startAppAccountSignIn: () => new Promise((resolve) => { finishStart = resolve }),
    stopAppAccountSignIn: async (...args) => { calls.push(args) },
  }
  const relay = relayAppAccountSignIn(api, 'codex', 'work')
  await Promise.resolve()
  relay.cancel()
  finishStart({ result: { run_id: 'our-run', running: true } })
  await relay.promise
  assert.deepEqual(calls, [['codex', 'work', 'our-run']])
})

test('an effect cancelled before its first turn does not start a login', async () => {
  let starts = 0
  const api = {
    async startAppAccountSignIn() {
      starts += 1
      return { run_id: 'only-run', done: { ok: true } }
    },
  }
  const discarded = relayAppAccountSignIn(api, 'codex', 'work')
  discarded.cancel()
  const active = relayAppAccountSignIn(api, 'codex', 'work')
  await Promise.all([discarded.promise, active.promise])
  assert.equal(starts, 1)
})

const TOLD = { supported: true, caution: null, reason: null, sign_in: 'page', key: null, identity_checked: true, models: false, usage: false }

test('an App says for itself whether it can have accounts, and an older machine only for Codex', () => {
  assert.equal(accountSupport({ id: 'pi', app_accounts: TOLD }).supported, true)
  assert.deepEqual(accountSupport({ id: 'codex', app_accounts_supported: true }), {
    supported: true, caution: null, reason: null, signIn: 'codex', key: null, identityChecked: true, models: false, usage: true,
  })
  assert.equal(accountSupport({ id: 'codex' }).supported, false)
  assert.equal(accountSupport({ id: 'pi', app_accounts_supported: true }).supported, false, 'the old flag speaks for Codex alone')
  assert.equal(accountSupport(undefined).supported, false)
  // The new answer wins over the old flag.
  assert.equal(accountSupport({ id: 'codex', app_accounts_supported: true, app_accounts: { ...TOLD, supported: false } }).supported, false)
})

test('a sign-in this console does not know is not started, and it says to update', () => {
  const support = accountSupport({ id: 'pi', app_accounts: { ...TOLD, sign_in: 'passkey' } })
  assert.equal(support.supported, false)
  assert.match(support.reason, /Update RMA/)
})

test('a key App describes its form', () => {
  const key = { label: 'API key', help_url: null, extra: { label: 'Team', required: true } }
  assert.deepEqual(accountSupport({ id: 'kilo', app_accounts: { ...TOLD, sign_in: 'key', key } }).key,
    { label: 'API key', helpUrl: null, extra: { label: 'Team', required: true } })
  assert.equal(accountSupport({ id: 'kilo', app_accounts: { ...TOLD, sign_in: 'key', key: null } }).key.label, 'API key')
})

test('a reconnect warns by whether this account’s identity is known, not by its App', () => {
  const checked = accountSupport({ id: 'opencode', app_accounts: { supported: true, sign_in: 'paste', identity_checked: true } })
  const unchecked = accountSupport({ id: 'cursor-agent', app_accounts: { supported: true, sign_in: 'key', identity_checked: false } })
  const warns = (support, account) => signInNotes(support, account).some((note) => /can’t check/.test(note))
  assert.equal(warns(checked, { identityKnown: false }), true, 'this login named nobody')
  assert.equal(warns(unchecked, { identityKnown: true }), false)
  assert.equal(warns(checked, {}), false, 'an older machine says it for the App')
  assert.equal(warns(unchecked, {}), true)
  assert.equal(warns(unchecked, { newAccount: true }), false)
})

test('a key nobody checked is saved, not signed in', () => {
  const words = (identityChecked, account) => savedKeyWords('Cursor', { identityChecked }, account).title
  assert.equal(words(false, { identity_known: false }), 'Key saved')
  assert.equal(words(true, { identity_known: true }), 'Signed in to Cursor')
  assert.equal(words(false, null), 'Key saved')
})

test('a key is typed only on the machine that keeps it', () => {
  assert.equal(keysStayHere({ deviceId: null, thisDevice: 'here' }), true)
  assert.equal(keysStayHere({ deviceId: 'here', thisDevice: 'here' }), true)
  assert.equal(keysStayHere({ deviceId: 'other', thisDevice: 'here' }), false)
  assert.equal(keysStayHere({ web: true }), false)
  assert.equal(keysStayHere({ phone: true }), false)
})

test('a chat names its account and never another one', () => {
  const accounts = [{ id: 'a', label: 'Work', status: 'ready' }, { id: 'b', label: 'Client', status: 'disconnected' }]
  const state = (accountId, more) => chatAccountState({ accountId, support: accountSupport({ id: 'pi', app_accounts: TOLD }), accounts, ...more })
  assert.equal(chatAccountName(state(null)), null)
  assert.equal(chatAccountNotice(state(null), 'Pi'), null)

  assert.equal(state('a').state, 'ready')
  assert.equal(chatAccountName(state('a')), 'Work')
  assert.equal(chatAccountNotice(state('a'), 'Pi'), null)

  assert.equal(chatAccountName(state('b')), 'Client')
  assert.equal(chatAccountNotice(state('b'), 'Pi').action, 'reconnect')

  assert.equal(chatAccountName(state('gone')), 'Deleted account')
  assert.equal(chatAccountNotice(state('gone'), 'Pi').action, 'new_chat')
})

test('a chat claims nothing about an account it cannot read yet', () => {
  const read = (more) => chatAccountState({ accountId: 'a', ...more })
  assert.equal(read({ loading: true }).state, 'checking')
  assert.equal(chatAccountName(read({ loading: true })), null)
  for (const unread of [read({ error: new Error('offline') }), read({ readable: false })]) {
    assert.equal(chatAccountName(unread), 'Added account')
    assert.equal(chatAccountNotice(unread, 'Pi'), null)
  }
  const lost = read({ support: accountSupport({ id: 'pi', app_accounts: { ...TOLD, supported: false, reason: 'Update Pi.' } }) })
  assert.deepEqual([chatAccountNotice(lost, 'Pi').before, chatAccountNotice(lost, 'Pi').action], ['Update Pi.', 'new_chat'])
})

test('a setting offers accounts only where the App has added ones', () => {
  const work = { id: 'a', label: 'Work', status: 'ready' }
  const client = { id: 'b', label: 'Client', status: 'disconnected' }
  const plan = { id: 'c', label: 'Plan', status: 'ready', auth_kind: CHATGPT_PLAN }
  assert.equal(savedAccountChoice([], null), null)
  assert.equal(savedAccountChoice([plan], null), null, 'a plan account stays on its own machine')
  assert.equal(savedAccountChoice(null, null), null)

  const fresh = savedAccountChoice([work, client, plan], null, { planHere: true })
  assert.deepEqual(fresh.items.map(({ id, disabled }) => [id, Boolean(disabled)]), [['existing', false], ['a', false], ['b', true], ['c', false]])
  assert.equal(pickedAccountId(fresh.selected.id), null)
  assert.equal(pickedAccountId('a'), 'a')

  const signedOut = savedAccountChoice([work, client], 'b')
  assert.equal(signedOut.selected.name, 'Client')
  assert.match(signedOut.problem, /signed out/)

  const gone = savedAccountChoice([work], 'gone')
  assert.equal(gone.selected.id, 'gone', 'a lost account is never swapped for another')
  assert.match(gone.problem, /Choose another/)
  assert.equal(savedAccountChoice(null, 'gone').problem, null, 'an unread list proves nothing')
})

test('an account offers its own models, or says that the list is not its own', async () => {
  const lists = { own: async () => [{ model: 'own' }], existing: async () => [{ model: 'existing' }] }
  const read = (over) => accountModels({ accountId: 'a', support: { models: true }, ...lists, ...over })
  const refused = (status) => async () => { throw Object.assign(new Error('no'), { status }) }

  assert.deepEqual(await read({ accountId: null }), { models: [{ model: 'existing' }], borrowed: false })
  assert.deepEqual(await read(), { models: [{ model: 'own' }], borrowed: false })
  assert.deepEqual(await read({ support: { models: false } }), { models: [{ model: 'existing' }], borrowed: true })
  assert.deepEqual(await read({ own: async () => null }), { models: [], borrowed: false }, 'an empty list is an answer')
  for (const status of [403, 404, 405]) {
    assert.deepEqual(await read({ own: refused(status) }), { models: [{ model: 'existing' }], borrowed: true }, 'an older machine')
  }
  await assert.rejects(read({ own: refused(502) }), 'a failed read is asked again, not replaced')
  await assert.rejects(read({ plan: true, own: refused(404) }), 'a plan never shows the list of an API key')
  assert.equal((await read({ plan: true, support: { models: false } })).borrowed, false)
})

test('choosing the waiting App again asks for its account, and changes nothing by itself', () => {
  const pick = (id, nextHarness, accounts = true) =>
    appPick(id, { chatApp: 'claude', nextApp: nextHarness && { harness: nextHarness }, accounts })
  assert.deepEqual(pick('codex', 'codex'), { act: 'ask', rechosen: true })
  assert.deepEqual(pick('codex', 'codex', false), { act: 'close' })
  assert.deepEqual(pick('codex', null), { act: 'ask', rechosen: false })
  assert.deepEqual(pick('codex', 'pi', false), { act: 'switch', rechosen: false })
  assert.deepEqual(pick('claude', 'codex'), { act: 'back' })
  assert.deepEqual(pick('claude', null), { act: 'close' })
  assert.deepEqual(pick('claude', 'claude'), { act: 'close' }, 'only a model is waiting')
})

test('the account of a saved setup is asked for only by its App on its machine', () => {
  const asked = setupAccount({ harness: 'pi', appAccountId: 'work' })
  const fits = (at) => setupAccountFits(asked, { harness: 'pi', thisDevice: 'here', ...at })
  assert.deepEqual([fits({}), fits({ target: 'here' }), fits({ target: 'box' }), fits({ harness: 'codex' })], [true, true, false, false])
  const remote = setupAccount({ harness: 'pi', appAccountId: 'work', target: 'box' })
  assert.equal(setupAccountFits(remote, { harness: 'pi', target: 'box', thisDevice: 'here' }), true)
  assert.equal(setupAccountFits(remote, { harness: 'pi', target: null, thisDevice: 'here' }), false)
  assert.equal(setupAccount({ harness: 'pi' }), null)
  assert.equal(setupAccountFits(null, { harness: 'pi' }), false)
})

test('a new chat never swaps the account it was asked to use for another sign-in', () => {
  const asked = { harness: 'pi', id: 'work', device: null }
  const want = (over) => wantedAccount({ asked, app: 'pi', apps: ['pi', 'codex'], supported: true, thisDevice: 'here', ...over })
  assert.deepEqual(want({}), { id: 'work', from: 'setup', lost: null })
  assert.equal(want({ supported: false }).lost, 'unsupported')
  assert.equal(want({ target: 'box' }).lost, 'machine')
  assert.equal(want({ app: 'codex', apps: ['codex'] }).lost, 'app')
  assert.deepEqual(want({ app: 'codex' }), { id: null, from: 'choice', lost: null }, 'another App was picked by hand')
  assert.equal(want({ app: null, apps: [] }).lost, null, 'the Apps are still loading')

  const last = (chosenId, supported) => wantedAccount({ chosenId, app: 'pi', apps: ['pi'], supported }).lost
  assert.deepEqual([last('work', false), last('work', true), last('existing', false), last(null, false)], ['unsupported', null, null, null])

  const accounts = [{ id: 'other', label: 'Other', status: 'ready' }]
  const lost = accountChoice(accounts, 'work', true, { lost: true })
  assert.deepEqual([lost.selected, lost.accountId, lost.blocked], [null, null, true])
  assert.deepEqual(lost.choices.map(({ id }) => id), ['existing', 'other'], 'and the person can choose')
  assert.equal(accountChoice([], null, true, { lost: true }).selected, null)
  // Deleted, though its App and machine are fine.
  assert.deepEqual([accountChoice(accounts, 'work', true).blocked, accountChoice(accounts, 'work', true).selected], [true, null])
})

test('New chat says in one line why an account is not the choice', () => {
  const says = (wanted, account) => {
    const { name, text } = wantedAccountWords({ id: 'work', from: 'setup', lost: null, ...wanted }, { account, appName: 'Pi', where: 'Box' })
    return `${name ?? ''}${text}`
  }
  assert.equal(says({ lost: 'unsupported' }), 'Pi can’t use this setup’s account on Box')
  assert.equal(says({ lost: 'unsupported', from: 'choice' }), 'Pi can’t use your last account on Box')
  assert.equal(says({ lost: 'machine' }), 'This setup’s Pi account isn’t on Box')
  assert.equal(says({ lost: 'app' }), 'This setup’s account is for an App that isn’t on Box')
  assert.equal(says({ from: 'choice' }), 'Your last Pi account isn’t on Box')
  assert.equal(says({}, { label: 'Work', status: 'disconnected' }), 'Work is signed out')
  assert.equal(says({ id: 'existing', from: 'choice' }), 'The main account is signed out')
})

test('a setting whose account cannot be used asks for another before it is saved', () => {
  const work = { id: 'a', label: 'Work', status: 'ready' }
  const refused = savedAccountChoice(null, 'a', { refused: 'Update Pi.' })
  assert.deepEqual([refused.lost, refused.problem, refused.selected.id], [true, 'Update Pi. Choose another sign-in.', 'a'])
  assert.deepEqual(refused.items.map(({ id, disabled }) => [id, Boolean(disabled)]), [['existing', false], ['a', true]])
  assert.equal(savedAccountChoice(null, null, { refused: 'Update Pi.' }), null)

  assert.equal(savedAccountChoice([work], 'gone').lost, true)
  assert.equal(savedAccountChoice([work], 'a').lost, false)
  assert.equal(savedAccountChoice([{ ...work, status: 'disconnected' }], 'a').lost, false, 'it can be reconnected')
  assert.equal(savedAccountChoice(null, 'a').lost, false, 'an unread list proves nothing')
  assert.match(savedAccountChoice(null, 'a', { failed: true }).problem, /Couldn’t check/)
  const hidden = savedAccountChoice([work], 'plan', { plansHidden: true })
  assert.equal(hidden.lost, false, 'the list of another device leaves plans out')
  assert.match(hidden.problem, /ChatGPT plan/)
})

test('naming an account uses the routes an older machine refuses', async () => {
  const api = new DaemonApi('http://127.0.0.1:1', 'test')
  const calls = []
  api.call = async (method, path, body) => {
    calls.push([method, path, body])
    return { result: { id: 'chat', harness: 'pi', app_account_id: body.app_account_id } }
  }
  await api.switchChatApp('chat', 'codex', 'pi', 'a')
  await api.switchChatApp('chat', 'codex', 'pi')
  await api.setNextApp('chat', { harness: 'pi', appAccountId: 'a' })
  await api.setNextApp('chat', null)
  assert.deepEqual(calls.map(([, path]) => path), [
    '/sessions/chat/app/with-app-account', '/sessions/chat/app', '/sessions/chat/next-app/with-app-account', '/sessions/chat/next-app',
  ])
  assert.equal('app_account_id' in calls[1][2], false)

  api.call = async () => ({ result: { id: 'chat', harness: 'pi' } })
  await assert.rejects(api.switchChatApp('chat', 'codex', 'pi', 'a'), /Could not confirm/, 'an answer on another sign-in is no success')

  api.call = async () => ({ result: { id: 'chat', harness: 'codex', endpoint_id: 'plan' } })
  assert.equal((await api.switchChatApp('chat', 'pi', 'codex', 'plan')).endpoint_id, 'plan', 'a ChatGPT plan account is the chat’s connection')
  await assert.rejects(api.switchChatApp('chat', 'pi', 'codex', 'other'), /Could not confirm/)

  const sent = []
  api.call = async (method, path, body) => { sent.push([method, path, body]) }
  await api.feedAppAccountSignIn('pi', 'a', 'run', 'code')
  await api.saveAppAccountKey('kilo', 'a', { key: 'made-up' })
  await api.saveRule({ name: 'x', app_account_id: null })
  assert.equal(sent[0][1], '/harnesses/pi/accounts/a/signin/run/input')
  assert.equal(sent[0][2].line, 'code')
  assert.deepEqual([sent[1][0], sent[1][1], 'extra' in sent[1][2]], ['PUT', '/harnesses/kilo/accounts/a/key', false])
  assert.equal(sent[2][2].app_account_id, null, 'null clears the account')
})

test('a name another account has is refused in plain words at the field', () => {
  const taken = Object.assign(new Error('Another Codex account has this name. Choose a different one.'), { status: 409 })
  assert.equal(accountFieldError(taken), 'Another Codex account has this name. Choose a different one.')
  const other = Object.assign(new Error('account registry is locked'), { status: 409 })
  assert.equal(accountFieldError(other), 'The daemon refused this: “account registry is locked”.')
})

test('New chat asks for an account only when there is a choice or a problem', () => {
  const work = { id: 'work', label: 'Work', status: 'ready' }
  const asks = (...args) => asksForAccountChoice(accountChoice(...args))
  assert.equal(asks([], null, true), false, 'the existing sign-in alone is no choice')
  assert.equal(asks([work], null, true), true)
  assert.equal(asks([work], null, false), false, 'one account, and no sign-in beside it')
  assert.equal(asks([], 'work', true), true, 'the account chosen last is gone')
  assert.equal(asks([{ ...work, status: 'disconnected' }], 'work', true), true)
  assert.equal(asks([], null, true, { lost: true }), true)
})

test('a wanted account that was signed out is named, and a lost one is not', () => {
  const accounts = [{ id: 'a', label: 'Work', status: 'disconnected' }, { id: 'b', status: 'ready' }]
  const find = (wanted, blocked = true) => signedOutAccount({ lost: null, ...wanted }, { blocked, accounts })
  assert.equal(find({ id: 'a' })?.label, 'Work')
  assert.equal(find({ id: 'b' }), null)
  assert.equal(find({ id: 'gone' }), null)
  assert.equal(find({ id: 'a', lost: 'machine' }), null)
  assert.equal(find({ id: 'a' }, false), null)
})

test('a new account gets the first free name after the main one', () => {
  assert.equal(nextAccountName([], 'Codex'), 'Codex 2')
  assert.equal(nextAccountName([{ label: 'Work' }, { label: 'Codex 2' }], 'Codex'), 'Codex 3')
  assert.equal(nextAccountName([{ label: 'Codex 3' }], 'Codex'), 'Codex 2')
})

test('Add offers each way to sign in that can work here, and a server last', () => {
  const ids = (app, options) => addAccountItems(app, options).map((item) => item.id)
  const codex = { id: 'codex', name: 'Codex' }
  const support = { supported: true, signIn: 'codex' }
  const methods = ['browser_oauth', 'device_code', CHATGPT_PLAN]
  assert.deepEqual(ids(codex, { support, methods, here: true, server: true }),
    ['account:browser_oauth', 'account:device_code', `account:${CHATGPT_PLAN}`, 'server'])
  assert.deepEqual(ids(codex, { support, methods }), ['account:device_code'])

  const kilo = { id: 'kilo', name: 'Kilo Code' }
  assert.deepEqual(addAccountItems(kilo, { support: { supported: true, signIn: 'key' } }), [{ id: 'account', name: 'Kilo Code key' }])
  assert.deepEqual(ids(kilo, { support: { supported: true, signIn: 'key' }, keysHere: false }), [], 'a key is typed on its own machine')

  assert.equal(addAccountItems({ id: 'claude', name: 'Claude Code' }, { support: { supported: true } })[0].name, 'Claude Code account')
  assert.equal(addAccountItems({ id: 'pi', name: 'Pi Agent', nativeSettings: true }, { support: { supported: true } })[0].name, 'Separate account')
  assert.deepEqual(ids({ id: 'freehand', name: 'Freehand' }, { support: { supported: false }, server: true }), ['server'])
})

test('an App that gave no answer still offers its sign-ins, and one not asked yet waits', () => {
  const codex = { id: 'codex', name: 'Codex' }
  const methods = ['device_code', 'browser_oauth', CHATGPT_PLAN]
  const told = (app_accounts) => accountSupport({ id: 'codex', app_accounts: { sign_in: 'codex', ...app_accounts } })
  const add = (support) => {
    const items = addAccountItems(codex, { support, methods, here: true, server: true })
    return [items.map((item) => item.id), addButton(codex, items, { pending: support.check === 'pending' })]
  }

  const silent = told({ supported: true, check: 'unanswered' })
  assert.equal(silent.check, 'unanswered')
  assert.deepEqual(add(silent), [
    ['account:browser_oauth', 'account:device_code', `account:${CHATGPT_PLAN}`, 'server'],
    { text: 'Add', label: 'Add to Codex' },
  ])

  const pending = told({ supported: false, check: 'pending' })
  assert.deepEqual(add(pending)[1], { text: 'Add', label: 'Checking Codex' })

  const old = told({ supported: false, reason: 'Update Codex to add accounts.' })
  assert.equal(old.reason, 'Update Codex to add accounts.')
  assert.deepEqual(add(old), [['server'], { text: 'Add server', label: 'Add your own server' }])

  // A machine from before this says nothing of a check, or something newer.
  assert.equal(told({ supported: true }).check, undefined)
  assert.equal(told({ supported: true, check: 'later' }).check, undefined)
})

test('a first sign-in that was given up leaves no account behind', async () => {
  const removed = []
  const api = (accounts, actions = ['delete']) => ({
    appAccounts: async () => ({ accounts, actions }),
    removeAppAccount: async (app, id) => { removed.push([app, id]) },
  })
  assert.deepEqual(await settleNewAccount(api([{ id: 'a', status: 'ready' }]), 'codex', 'a'), { ready: true })
  assert.deepEqual(await settleNewAccount(api([]), 'codex', 'a'), { ready: false })
  assert.deepEqual(await settleNewAccount(api([{ id: 'a', status: 'signed_out' }], []), 'codex', 'a'), { ready: false })
  assert.deepEqual(removed, [])
  assert.deepEqual(await settleNewAccount(api([{ id: 'a', status: 'signed_out' }, { id: 'b', status: 'signed_out' }]), 'codex', 'a'), { ready: false })
  assert.deepEqual(removed, [['codex', 'a']])
})
