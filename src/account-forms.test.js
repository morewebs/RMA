import assert from 'node:assert/strict'
import { after, before, test } from 'node:test'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { createServer } from 'vite'

let vite, KeptAccountList
before(async () => {
  vite = await createServer({ configFile: false, server: { middlewareMode: true, hmr: false, watch: null },
    optimizeDeps: { noDiscovery: true }, oxc: { jsx: { runtime: 'automatic' } } })
  ;({ KeptAccountList } = await vite.ssrLoadModule('/src/AppAccounts.jsx'))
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
