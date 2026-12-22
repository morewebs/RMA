import { createServer } from 'vite'
import { createMockBackend } from './mock-preview/backend.mjs'

// Separate origin/storage and opt-in process; normal dev and production are untouched.
const backend = createMockBackend()
const port = Number(process.env.OPENREMOTE_MOCK_PORT ?? 5176)
// The island's window is transparent: in a browser it sits on a stand-in desktop.
const backdrop = (url = '') => (url.includes('window=island')
  ? [{ tag: 'style', injectTo: 'head', children: 'html { background: #3d4a5c !important }' }]
  : [])

const server = await createServer({
  server: { host: '127.0.0.1', port, strictPort: true },
  plugins: [{
    name: 'openremote-mock-preview',
    transformIndexHtml: { order: 'pre', handler: (_html, { originalUrl }) => [...backdrop(originalUrl), {
      tag: 'script', injectTo: 'head-prepend', children: `
        localStorage.setItem('openremote-daemon-url', location.origin + '/__mock');
        localStorage.setItem('openremote-daemon-token', 'mock-preview');
        localStorage.setItem('openremote-onboarded', '1');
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
console.log(`\nOpenRemote mock preview: http://127.0.0.1:${port}/#new\nReal UI + Vite hot reload. Sample API data only. No daemon or agents.\n`)
for (const signal of ['SIGINT', 'SIGTERM']) process.once(signal, async () => {
  backend.close()
  await server.close()
  process.exit(0)
})
