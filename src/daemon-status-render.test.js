import assert from 'node:assert/strict'
import { after, before, test } from 'node:test'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { createServer } from 'vite'

let vite, DaemonStatus, ConsoleContext
before(async () => {
  vite = await createServer({ configFile: false, server: { middlewareMode: true, hmr: false, watch: null },
    optimizeDeps: { noDiscovery: true }, oxc: { jsx: { runtime: 'automatic' } } })
  ;({ default: DaemonStatus } = await vite.ssrLoadModule('/src/DaemonStatus.jsx'))
  ;({ ConsoleContext } = await vite.ssrLoadModule('/src/state/console.jsx'))
})
after(() => vite?.close())

// In a browser tab there is no shell to restart the service, so Try now is
// left out. Reload is then the screen's one recovery and must look like it.
test('when reloading is the only recovery, Reload RMA is the screen\'s button, not a text link', () => {
  const value = { daemon: null, connection: { state: 'error', error: 'connection refused' }, retryDaemon() {} }
  const html = renderToStaticMarkup(createElement(ConsoleContext.Provider, { value },
    createElement(DaemonStatus, { onManualConnect() {} })))
  assert.match(html, /<button[^>]*class="ds-cta ds-reload"[^>]*>Reload RMA<\/button>/)
  assert.match(html, /<button[^>]*class="ds-link"[^>]*>Connect by address instead<\/button>/)
})
