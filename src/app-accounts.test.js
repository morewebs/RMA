import assert from 'node:assert/strict'
import test from 'node:test'
import { DaemonApi } from './api/daemon.js'
import { CHATGPT_PLAN, accountChoice, accountScope, arrangeAccounts, codexSignInChoices, moveAccount, relayAppAccountSignIn } from './app-accounts.js'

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
