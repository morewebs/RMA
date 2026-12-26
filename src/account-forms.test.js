import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { after, before, test } from 'node:test'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { createServer } from 'vite'

let vite, KeptAccountList, AccountEditor, AppUsage, ConsoleContext, useSavedAccountChoice
before(async () => {
  vite = await createServer({ configFile: false, server: { middlewareMode: true, hmr: false, watch: null },
    optimizeDeps: { noDiscovery: true }, oxc: { jsx: { runtime: 'automatic' } } })
  ;({ KeptAccountList, AccountEditor } = await vite.ssrLoadModule('/src/AppAccounts.jsx'))
  ;({ default: AppUsage } = await vite.ssrLoadModule('/src/AppUsage.jsx'))
  ;({ ConsoleContext } = await vite.ssrLoadModule('/src/state/console.jsx'))
  ;({ useSavedAccountChoice } = await vite.ssrLoadModule('/src/use-app-accounts.js'))
})
after(() => vite?.close())

const render = (component, props) => renderToStaticMarkup(createElement(component, props))

test('accounts of an App that is gone can be disconnected and deleted, and nothing else', () => {
  const accounts = [{ id: 'a', label: 'Work', status: 'ready' }, { id: 'b', label: 'Home', status: 'disconnected' }]
  const html = render(KeptAccountList, { name: 'Cursor', accounts, canDelete: true, onEdit() {} })
  const buttons = [...html.matchAll(/<button[^>]*aria-label="([^"]+)"/g)].map(([, label]) => label)
  assert.deepEqual(buttons, ['Disconnect Work', 'Delete Work', 'Delete Home'])
  assert.equal(render(KeptAccountList, { name: 'Cursor', accounts: [], canDelete: true, onEdit() {} }), '')
})

test('the name of an account has room for a refusal before there is one', () => {
  const editor = (kind) => render(AccountEditor, { editor: { kind, account: { label: 'Work' } }, appName: 'Codex', onSave() {}, onClose() {} })
  assert.match(editor('rename'), /dv-apps-editor-error/)
  assert.doesNotMatch(editor('delete'), /dv-apps-editor-error/)
})

test('a bot or automation says when its App cannot use its account, and lets nothing be saved', () => {
  const choice = (app, more = {}) => {
    let answer
    const Form = () => {
      answer = useSavedAccountChoice({
        apiFor: () => ({}), capabilities: { app_account_choice: true, harnesses: [app], ...more }, appId: 'pi', savedId: 'work',
      })
      return null
    }
    render(Form)
    return [answer.lost, answer.problem]
  }
  const pi = (told) => ({ id: 'pi', app_accounts: { sign_in: 'paste', ...told } })
  assert.deepEqual(choice(pi({ supported: true })), [false, null], 'its list is still on its way')
  assert.deepEqual(choice(pi({ supported: false, reason: 'Update Pi.' })), [true, 'Update Pi. Choose another sign-in.'])
  assert.equal(choice({ id: 'pi' })[0], true, 'a machine that knows no accounts')
  assert.equal(choice({ id: 'codex' })[0], true, 'the App is gone')
  assert.equal(choice(pi({ supported: true }), { app_account_choice: false })[0], true, 'a machine that would ignore the choice')
})

test('the forms and New chat wait for a choice instead of going on without the account', () => {
  const read = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')
  const form = read('AutomationForm.jsx')
  assert.match(form, /!accountChoice\?\.lost &&/)
  assert.doesNotMatch(form, /if \(id !== machineId\) setAccountId\(null\)/, 'a new machine does not drop the account unasked')
  assert.match(read('BotRun.jsx'), /run\.accounts\.problem/, 'a bot says when its account is gone')
  const newchat = read('NewChat.jsx')
  assert.match(newchat, /const accountsBlocked = Boolean\(accountLost\)/)
  assert.match(newchat, /const canStart = canPlace && \(settling \|\| \(!accountsBlocked && !planModelsBlocked\)\)/)
  const canSend = newchat.slice(newchat.indexOf('const canPlace ='), newchat.indexOf('const sendWhy ='))
  assert.doesNotMatch(canSend, /needsSignIn|looksSignedOut/, 'an App with a key of its own reads as signed out, and still works')
  // A choice that is due stays in sight; only the App's own sign-in waits under More.
  assert.match(newchat, /const showsAccount = picksAccount && Boolean\(accountNote \|\| !chosenAccount\.selected \|\| pickedAccountId/)
})

test('App usage goes by the machine that runs the chat, not by this one', () => {
  const machine = (usage) => ({ harnesses: [{ id: 'pi', app_accounts: { supported: true, sign_in: 'paste', usage } }] })
  const says = (executor, here, there) => {
    const value = {
      apiFor: () => ({}), capabilities: machine(here), thisDevice: 'here', machineId: 'here',
      capabilitiesFor: async () => machine(there), lastCapabilities: () => machine(there),
    }
    const chat = { id: 'c', harness: 'pi', executor, appAccountId: 'a' }
    const html = renderToStaticMarkup(createElement(ConsoleContext.Provider, { value }, createElement(AppUsage, { chat })))
    return /doesn’t report limits/.test(html)
  }
  assert.equal(says('there', true, false), true)
  assert.equal(says('there', false, true), false)
  assert.equal(says('here', false, true), true)
})
