import assert from 'node:assert/strict'
import { after, before, test } from 'node:test'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { createServer } from 'vite'

let vite, KeptAccountList, AccountEditor, AppUsage, ConsoleContext
before(async () => {
  vite = await createServer({ configFile: false, server: { middlewareMode: true, hmr: false, watch: null },
    optimizeDeps: { noDiscovery: true }, oxc: { jsx: { runtime: 'automatic' } } })
  ;({ KeptAccountList, AccountEditor } = await vite.ssrLoadModule('/src/AppAccounts.jsx'))
  ;({ default: AppUsage } = await vite.ssrLoadModule('/src/AppUsage.jsx'))
  ;({ ConsoleContext } = await vite.ssrLoadModule('/src/state/console.jsx'))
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
