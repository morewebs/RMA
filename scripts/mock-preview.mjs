import { createHash } from 'node:crypto'
import { readFileSync, realpathSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { createServer } from 'vite'
import { createMockBackend } from './mock-preview/backend.mjs'

// Separate origin/storage and opt-in process; normal dev and production are untouched.
const backend = createMockBackend({ scenario: process.env.OPENREMOTE_MOCK_SCENARIO || 'default' })
const port = Number(process.env.OPENREMOTE_MOCK_PORT ?? 5176)
// The island's window is transparent: in a browser it sits on a stand-in desktop.
const backdrop = (url = '') => (url.includes('window=island')
  ? [{ tag: 'style', injectTo: 'head', children: 'html { background: #3d4a5c !important }' }]
  : [])

// The web console, on the same sample data: signed in, and with a link to the
// one computer of the account that is this backend.
const webConsole = `
        localStorage.setItem('openremote-web-tokens', JSON.stringify({ access: 'mock-preview', refresh: null, expiresAt: 0 }));
        window.__OPENREMOTE_CLOUD__ = { api: location.origin + '/__mock', issuer: location.origin + '/__mock' };
        window.__OPENREMOTE_PEER__ = {
          ensureDevice: async () => ({ id: 'preview-browser' }), knowDevices() {}, close() {},
          fetchFor: (machine) => (url, init) => { const at = new URL(url); return fetch('/__mock' + at.pathname + at.search, { ...init, headers: { ...init?.headers, 'x-preview-machine': machine } }) },
        };`

// Signing in on this computer belongs to the desktop app, and its button opens
// the provider's own page. The preview offers it in a browser, and every App
// sign-in opens the stand-in page instead: nothing here may reach a provider.
const DESKTOP_ONLY = /\bhasTauri && (?=!isMobile && !(?:props\.)?web\b)/g
// The Focus timer runs in the desktop shell. A stand-in keeps its time here.
const FOCUS_SHELL = new URL('./mock-preview/focus-shell.js', import.meta.url)
// So do the switches that keep RMA running on this computer.
const THIS_COMPUTER = new URL('./mock-preview/this-computer.js', import.meta.url)
const OPEN_PAGE = 'export async function openAppSignInPage(address) {'
function previewSignIn(code, id) {
  const file = id.split('?')[0].replaceAll('\\', '/')
  if (file.endsWith('/src/features/focus/focus-ipc.js')) return readFileSync(FOCUS_SHELL, 'utf8')
  if (file.endsWith('/src/features/machines/this-computer.js')) return readFileSync(THIS_COMPUTER, 'utf8')
  if (file.endsWith('/src/app-signin.js')) {
    if (!code.includes(OPEN_PAGE)) throw new Error('The mock preview can no longer replace openAppSignInPage. Update scripts/mock-preview.mjs.')
    return code.replace(OPEN_PAGE, `${OPEN_PAGE}\n  address = location.origin + '/__mock/__preview/signin'`)
  }
  const changed = /\/src\/.+\.jsx?$/.test(file) ? code.replace(DESKTOP_ONLY, '') : code
  return changed === code ? null : changed
}

// Worktrees can share one node_modules, where Vite keeps its cache: a second
// preview would rewrite the files the first one is serving.
const cacheKey = createHash('sha256').update(`${process.cwd()}:${port}`).digest('hex').slice(0, 12)

// The shared node_modules can be a link to another checkout. Vite serves files
// by their real path, so fonts there need that folder allowed.
const allow = [process.cwd(), realpathSync('node_modules')]

const server = await createServer({
  cacheDir: join(tmpdir(), `rma-mock-preview-${cacheKey}`),
  server: { host: '127.0.0.1', port, strictPort: true, fs: { allow } },
  plugins: [{
    name: 'openremote-mock-preview',
    enforce: 'pre',
    transform: previewSignIn,
    transformIndexHtml: { order: 'pre', handler: (_html, { originalUrl }) => [...backdrop(originalUrl), {
      tag: 'script', injectTo: 'head-prepend', children: `
        localStorage.setItem('openremote-daemon-url', location.origin + '/__mock');
        localStorage.setItem('openremote-daemon-token', 'mock-preview');
        localStorage.setItem('openremote-onboarded', '1');${originalUrl?.startsWith('/web.html') ? webConsole : ''}
      `,
    }] },
    configureServer(vite) {
      vite.middlewares.use((req, res, next) => {
        if (!req.url.startsWith('/__mock/')) return next()
        req.url = req.url.slice('/__mock'.length)
        return backend.handle(req, res)
      })
    },
  }],
})
await server.listen()
console.log(`\nRMA mock preview: http://127.0.0.1:${port}/#new\nThe web console:  http://127.0.0.1:${port}/web.html\nReal UI + Vite hot reload. Sample API data only. No daemon or agents.\n`)
for (const signal of ['SIGINT', 'SIGTERM']) process.once(signal, async () => {
  backend.close()
  await server.close()
  process.exit(0)
})
