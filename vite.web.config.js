// The web console's build: the same React sources as the desktop, a different
// entry (no shell, no daemon sidecar) and its own output folder, so the
// desktop bundle and its Tauri configuration are untouched.
//
// `base: '/app/'` is where the shipped page lives; a dev or preview server
// serves the same tree under that path, which keeps asset URLs identical
// between the two.
import { readFileSync, renameSync, writeFileSync } from 'node:fs'
import { createHash } from 'node:crypto'
import { join } from 'node:path'

import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import { frontendWatch } from './vite.watch.js'
import { workspaceBoot } from './vite.workspace-boot.js'
import { featureViews } from './vite.features.js'

const pairingFixture = process.env.OPENREMOTE_PAIRING_FIXTURE
const fixtureOrigin = pairingFixture === 'https://api.moreweb.space' ||
  /^http:\/\/127\.0\.0\.1:\d+$/.test(pairingFixture ?? '') ? pairingFixture : null

// A static host answers the address with the trailing slash from the folder's
// `index.html`, so the page a person opens at `/app/` has to carry that name.
// The source keeps its own name because the desktop build owns `index.html` at
// the repository root, and only the file is renamed: `base` already makes every
// asset URL absolute, so nothing inside the page moves.
function indexAtTheSiteRoot() {
  return {
    name: 'index-at-the-site-root',
    apply: 'build',
    enforce: 'post',
    writeBundle(options, bundle) {
      const out = options.dir
      if (!out) return
      const page = Object.keys(bundle).find((name) => name.endsWith('.html'))
      if (!page) return
      if (page !== 'index.html') renameSync(join(out, page), join(out, 'index.html'))

      // Prime the entry and workspace together, but not optional document
      // workers. A startup document is never cached without its own bundle.
      const files = new Set(['appearance-boot.js', 'ui-recovery.css', 'app-icon.svg', 'manifest.webmanifest'])
      const visit = (chunk) => {
        if (chunk?.type !== 'chunk' || files.has(chunk.fileName)) return
        files.add(chunk.fileName)
        for (const css of chunk.viteMetadata?.importedCss ?? []) files.add(css)
        for (const dependency of chunk.imports) visit(bundle[dependency])
      }
      const chunks = Object.values(bundle).filter((item) => item.type === 'chunk')
      const entry = chunks.find((chunk) => chunk.isEntry && chunk.facadeModuleId?.endsWith('/web.html'))
        ?? chunks.find((chunk) => chunk.isEntry)
      if (!entry) throw new Error('Unable to find the web console entry')
      visit(entry)
      visit(chunks.find((chunk) => chunk.name === 'WebShell'))
      const workerFile = join(out, 'sw.js')
      const worker = readFileSync(workerFile, 'utf8')
      const index = join(out, 'index.html')
      const document = readFileSync(index, 'utf8')
      const signature = createHash('sha256').update(worker).update(document)
      for (const file of [...files].sort()) signature.update(file).update(readFileSync(join(out, file)))
      const build = { revision: signature.digest('hex').slice(0, 16), entry: entry.fileName, assets: [...files].sort() }
      const marker = 'const STARTUP_BUILD = null'
      if (!worker.includes(marker)) throw new Error('Web startup cache marker is missing')
      writeFileSync(index, document.replace('</head>', () => `  <meta name="rma-ui-build" content="${build.revision}" />\n  </head>`))
      writeFileSync(workerFile, worker.replace(marker, `const STARTUP_BUILD = ${JSON.stringify(build)}`))
    },
  }
}

export default defineConfig({
  base: '/app/',
  plugins: [workspaceBoot(), featureViews(), react(), frontendWatch(), indexAtTheSiteRoot()],
  build: {
    outDir: 'dist-web',
    emptyOutDir: true,
    rollupOptions: {
      input: 'web.html',
    },
  },
  server: {
    host: '127.0.0.1',
    port: 5176,
    strictPort: true,
    proxy: fixtureOrigin ? {
      '/app/__pairing-fixture': {
        target: fixtureOrigin,
        changeOrigin: true,
        rewrite: (path) => path.replace('/app/__pairing-fixture', '/v1/openremote'),
      },
    } : undefined,
  },
  preview: {
    host: '127.0.0.1',
    port: 5177,
    strictPort: true,
  },
})
