// The files of the preview's machines, in memory: enough of a file system to
// walk through, change, search and break.

import { randomUUID } from 'node:crypto'
import { crc32, deflateSync } from 'node:zlib'

const HOUR = 3_600_000
const DAY = 24 * HOUR
const windows = (path) => /^[a-z]:/i.test(path)
const split = (path) => path.split(windows(path) ? /[\\/]+/ : /\/+/).filter(Boolean)
const join = (folder, name) => {
  const slash = windows(folder) ? '\\' : '/'
  return folder.endsWith(slash) ? folder + name : folder + slash + name
}
const refuse = (status, error, code) => Object.assign(new Error(error), { status, code })

/** A picture of `size` pixels in a colour of its own. */
function png(hue, size = 256) {
  const rows = Buffer.alloc((size * 3 + 1) * size)
  const channel = (n, light) => { const k = (n + hue / 30) % 12; return Math.round(255 * (light - 0.55 * Math.min(light, 1 - light) * Math.max(-1, Math.min(k - 3, 9 - k, 1)))) }
  for (let y = 0; y < size; y += 1) {
    for (let x = 0; x < size; x += 1) {
      const inside = Math.hypot(x - size / 2, y - size / 2) < size * 0.3
      const light = inside ? 0.82 : 0.3 + 0.25 * (y / size)
      rows.set([channel(0, light), channel(8, light), channel(4, light)], y * (size * 3 + 1) + 1 + x * 3)
    }
  }
  const chunk = (type, data) => {
    const body = Buffer.concat([Buffer.from(type), data])
    const out = Buffer.alloc(body.length + 8)
    out.writeUInt32BE(data.length, 0)
    body.copy(out, 4)
    out.writeUInt32BE(crc32(body), body.length + 4)
    return out
  }
  const head = Buffer.alloc(13)
  head.writeUInt32BE(size, 0)
  head.writeUInt32BE(size, 4)
  head.set([8, 2, 0, 0, 0], 8)
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', head), chunk('IDAT', deflateSync(rows)), chunk('IEND', Buffer.alloc(0))])
}

const TAX = `import { rates } from './rates'

// Sums each line first, so the total matches what is printed.
export function taxFor(lines, region) {
  const rate = rates[region] ?? 0
  return lines.reduce((sum, line) => sum + Math.round(line.price * line.count * rate), 0)
}

export const withTax = (lines, region) => {
  const net = lines.reduce((sum, line) => sum + line.price * line.count, 0)
  return { net, tax: taxFor(lines, region), total: net + taxFor(lines, region) }
}
`
const README = `# shop-api

The API behind the shop.

## Start it

\`\`\`sh
npm install
npm run dev
\`\`\`

It listens on \`localhost:3000\`.
`
const LONG = 'a-file-whose-name-goes-on-and-on-because-somebody-exported-it-from-a-spreadsheet-on-a-friday-evening-final-v2-really-final.csv'
const lines = (n, line) => Array.from({ length: n }, (_, i) => line(i)).join('\n') + '\n'
const shop = {
  '.git': { HEAD: 'ref: refs/heads/main\n' },
  '.env': 'DATABASE_URL=postgres://localhost/shop\n',
  '.gitignore': 'node_modules\ndist\n',
  src: {
    checkout: { 'cart.ts': "export const emptyCart = () => ({ lines: [] })\n", 'tax.ts': TAX, 'tax.test.ts': "import { taxFor } from './tax'\n\ntest('rounds each line', () => {\n  expect(taxFor([{ price: 199, count: 3 }], 'DE')).toBe(113)\n})\n", 'rates.ts': 'export const rates = { DE: 0.19, FR: 0.2 }\n' },
    'server.ts': "import { createServer } from 'node:http'\n\ncreateServer(app).listen(3000)\n",
    empty: {},
  },
  logs: { 'server.log': lines(60_000, (i) => `2026-12-29T10:${String(Math.floor(i / 1000)).padStart(2, '0')}:00Z INFO request ${i} served in ${(i * 7) % 90} ms`) },
  public: Object.fromEntries(Array.from({ length: 24 }, (_, i) => [`product-${String(i + 1).padStart(2, '0')}.png`, png(i * 15)])),
  many: Object.fromEntries(Array.from({ length: 6000 }, (_, i) => [`order-${i + 1}.json`, `{ "order": ${i + 1} }\n`])),
  data: { [LONG]: 'sku,price\n1,2\n', 'shop.db': Buffer.alloc(40_000), 'dump.bin': Buffer.alloc(9 * 1024 * 1024, 7) },
  'README.md': README,
  'logo.svg': '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><circle cx="32" cy="32" r="28" fill="#8ebfff"/><path d="M20 34l9 9 16-20" fill="none" stroke="#0e0e0e" stroke-width="6"/></svg>',
  'package.json': '{\n  "name": "shop-api",\n  "scripts": { "dev": "tsx watch src/server.ts" }\n}\n',
}
const site = { 'index.html': '<!doctype html>\n<title>Website</title>\n<h1>Hello</h1>\n', 'style.css': 'body { font: 16px sans-serif; }\n' }
const TREES = {
  'hetzner-1': { root: '/', home: '/home/dev', tree: { srv: { 'shop-api': shop, website: site }, home: { dev: { '.ssh': {}, notes: { 'todo.md': '- Renew the certificate\n' } } }, etc: { hosts: '127.0.0.1 localhost\n' } } },
  'gpu-box': { root: '/', home: '/home/dev', tree: { data: { ranking: { 'train.py': 'import torch\n\nprint(torch.cuda.device_count())\n', 'metrics.csv': 'step,loss\n1,0.9\n' } }, home: { dev: {} } } },
  studio: { root: '/', home: '/Users/sam', tree: { Users: { sam: { Icons: Object.fromEntries(Array.from({ length: 9 }, (_, i) => [`icon-${i + 1}.png`, png(i * 40, 128)])), Desktop: {}, Documents: {}, Downloads: {} } } } },
  'win-build': { root: 'C:\\', home: 'C:\\Users\\build', tree: { Users: { build: { Desktop: {}, Downloads: {} } }, app: { 'build.ps1': 'msbuild app.sln /p:Configuration=Release\n' } } },
}
const HERE = { root: 'C:\\', home: 'C:\\Users\\alex', tree: { Users: { alex: { Desktop: {}, Documents: { 'plan.md': '# Plan\n' }, Downloads: { 'invoice.pdf': '%PDF-1.4\n' } } }, work: { app: { 'main.js': "console.log('hello')\n" } } } }

const MARKS = { 'tax.ts': 'modified', 'tax.test.ts': 'added' }

export function createMockFiles({ now = Date.now } = {}) {
  const disks = new Map()
  const bins = new Map()
  const uploads = new Map()
  const works = new Map()
  let slow = 0
  let down = new Set()
  const node = (value, depth = 0) => (typeof value === 'string' || Buffer.isBuffer(value)
    ? { data: Buffer.from(value), at: now() - (depth * 7 + 1) * HOUR }
    : { children: new Map(Object.entries(value).map(([name, each], i) => [name, node(each, depth + i)])), at: now() - depth * DAY })
  const disk = (machine) => {
    if (!disks.has(machine)) {
      const from = TREES[machine] ?? HERE
      disks.set(machine, { ...from, top: node(from.tree) })
    }
    return disks.get(machine)
  }
  const find = (machine, path) => {
    const names = split(path).slice(windows(path) ? 1 : 0)
    let at = disk(machine).top
    for (const name of names) {
      at = at?.children?.get(name)
      if (!at) throw refuse(404, 'It is not there.', 'missing')
    }
    return at
  }
  const parent = (path) => {
    const names = split(path)
    const name = names.pop()
    if (windows(path)) return names.length ? [names.length === 1 ? `${names[0]}\\` : names.join('\\'), name] : [null, name]
    return name === undefined ? [null, '/'] : [`/${names.join('/')}`, name]
  }
  const entry = (name, at) => ({ name, folder: Boolean(at.children), ...(name.startsWith('.') ? { hidden: true } : {}), size: at.data?.length ?? 0, modified_ms: Math.round(at.at) })
  const stamp = (at) => `${at.data.length}-${Math.round(at.at)}`
  const free = (folder, name) => {
    const dot = name.lastIndexOf('.')
    for (let n = 2, next = name; ; n += 1) {
      if (!folder.children.has(next)) return next
      next = dot > 0 ? `${name.slice(0, dot)} ${n}${name.slice(dot)}` : `${name} ${n}`
    }
  }
  const twin = (at) => (at.data ? { data: at.data, at: at.at } : { at: at.at, children: new Map([...at.children].map(([name, each]) => [name, twin(each)])) })
  const later = (result) => {
    if (!slow) return { done: true, ...result }
    const id = randomUUID()
    works.set(id, { until: now() + slow, result })
    return { done: false, work: id, files: 0, bytes: 0 }
  }

  function act(machine, method, route, query, body) {
    const path = query.get('path')
    if (route === 'places') {
      const { home, root } = disk(machine)
      const under = [...find(machine, home).children].filter(([name, each]) => each.children && !name.startsWith('.')).map(([name]) => ({ name, path: join(home, name), kind: 'folder' }))
      return { places: [{ name: 'Home', path: home, kind: 'home' }, ...under, { name: windows(root) ? 'C:' : 'System', path: root, kind: 'disk' }] }
    }
    if (route === 'list') {
      const at = find(machine, path)
      if (!at.children) throw refuse(400, 'This is a file.', 'refused')
      const entries = [...at.children].map(([name, each]) => entry(name, each))
      return { path, parent: parent(path)[0], entries: entries.slice(0, 5000), more: entries.length > 5000 }
    }
    if (route === 'about') return { path, ...entry(parent(path)[1], find(machine, path)), read_only: path.startsWith('/etc') }
    if (route === 'read') {
      const at = find(machine, path)
      const from = Number(query.get('from') ?? 0)
      return { bytes: at.data.subarray(from, from + Number(query.get('size') ?? 1024 * 1024)) }
    }
    if (route === 'text' && method === 'GET') {
      const at = find(machine, path)
      if (at.data.length > 4 * 1024 * 1024 || at.data.includes(0)) throw refuse(400, 'This file is not text.', 'refused')
      return { path, content: at.data.toString('utf8'), stamp: stamp(at), size: at.data.length, modified_ms: Math.round(at.at), read_only: path.startsWith('/etc'), encoding: null }
    }
    if (route === 'text') {
      const at = find(machine, body.path)
      if (body.stamp && body.stamp !== stamp(at)) throw refuse(409, 'It changed meanwhile.', 'changed')
      at.data = Buffer.from(body.content)
      at.at = now()
      return { path: body.path, stamp: stamp(at), size: at.data.length, modified_ms: Math.round(at.at) }
    }
    if (route === 'find') {
      const words = query.get('query').toLowerCase()
      const inText = query.get('text') === 'true'
      const matches = []
      const walk = (at, under) => {
        for (const [name, each] of at.children) {
          if (matches.length >= 200 || name === '.git') continue
          const here = under ? `${under}/${name}` : name
          if (!inText && name.toLowerCase().includes(words)) matches.push({ path: here, folder: Boolean(each.children) })
          if (inText && each.data && each.data.length < 100_000 && !each.data.includes(0)) {
            for (const [i, text] of each.data.toString().split('\n').entries()) if (text.toLowerCase().includes(words) && matches.length < 200) matches.push({ path: here, folder: false, line: i + 1, text })
          }
          if (each.children) walk(each, here)
        }
      }
      walk(find(machine, query.get('folder')), '')
      return { matches, more: matches.length >= 200 }
    }
    if (route === 'changes') {
      const folder = query.get('folder')
      if (!folder.startsWith('/srv/shop-api')) return { repository: false }
      const changes = folder.endsWith('/checkout') ? { ...MARKS, 'old-tax.ts': 'deleted' } : folder.endsWith('/src') ? { checkout: 'changed' } : folder === '/srv/shop-api' ? { src: 'changed' } : {}
      return { repository: true, branch: 'main', all: null, changes }
    }
    if (route === 'create') {
      const folder = find(machine, body.folder)
      if (folder.children.has(body.name)) throw refuse(409, `${body.name} is already there.`, 'exists')
      folder.children.set(body.name, body.kind === 'folder' ? { children: new Map(), at: now() } : { data: Buffer.alloc(0), at: now() })
      return { path: join(body.folder, body.name) }
    }
    if (route === 'rename') {
      const [folder, name] = parent(body.path)
      const { children } = find(machine, folder)
      if (children.has(body.name)) throw refuse(409, `${body.name} is already there.`, 'exists')
      const each = children.get(name)
      children.delete(name)
      children.set(body.name, each)
      return { path: join(folder, body.name) }
    }
    if (route === 'copy' || route === 'move') {
      const into = find(machine, body.folder)
      const paths = body.paths.map((from) => {
        const [folder, name] = parent(from)
        const each = find(machine, from)
        if (route === 'move') {
          if (into.children.has(name)) throw refuse(409, `${name} is already there.`, 'exists')
          find(machine, folder).children.delete(name)
          into.children.set(name, each)
          return join(body.folder, name)
        }
        const next = free(into, name)
        into.children.set(next, twin(each))
        return join(body.folder, next)
      })
      return later({ paths })
    }
    if (route === 'delete') {
      const items = body.paths.map((from) => {
        const [folder, name] = parent(from)
        const each = find(machine, from)
        find(machine, folder).children.delete(name)
        return { name, from, folder: Boolean(each.children), each }
      })
      if (body.for_good) return later({})
      const binned = { id: randomUUID(), at_ms: now(), items }
      bins.set(machine, [binned, ...(bins.get(machine) ?? [])])
      return later({ binned: { ...binned, items: items.map(({ each, ...item }) => item) } })
    }
    if (route === 'bin' && method === 'GET') return { binned: (bins.get(machine) ?? []).map((one) => ({ ...one, items: one.items.map(({ each, ...item }) => item) })) }
    if (route === 'bin') { bins.set(machine, []); return later({}) }
    const restore = route.match(/^bin\/(.+)\/restore$/)
    if (restore) {
      const one = (bins.get(machine) ?? []).find(({ id }) => id === restore[1])
      if (!one) throw refuse(404, 'It is not in the bin any more.', 'missing')
      bins.set(machine, bins.get(machine).filter((each) => each !== one))
      return later({ paths: one.items.map(({ from, each }) => {
        const [folder, name] = parent(from)
        const into = find(machine, folder)
        const next = free(into, name)
        into.children.set(next, each)
        return join(folder, next)
      }) })
    }
    const work = route.match(/^work\/(.+)$/)
    if (work) {
      const held = works.get(work[1])
      if (!held) throw refuse(404, 'It ended.', 'missing')
      if (now() < held.until) return { done: false, work: work[1], files: 3, bytes: 2_400_000 }
      works.delete(work[1])
      return { done: true, ...held.result }
    }
    if (route === 'upload') {
      const id = `${machine}\n${path}\n${query.get('id')}`
      if (method === 'GET') return { received: uploads.get(id)?.length ?? 0 }
      if (method === 'DELETE') { uploads.delete(id); return {} }
      const [folder, name] = parent(path)
      const into = find(machine, folder)
      if (into.children.has(name) && query.get('replace') !== 'true') throw refuse(409, `${name} is already there.`, 'exists')
      const whole = Buffer.concat([uploads.get(id) ?? Buffer.alloc(0), body])
      const done = whole.length >= Number(query.get('total'))
      if (done) { uploads.delete(id); into.children.set(name, { data: whole, at: now() }) } else uploads.set(id, whole)
      return { received: whole.length, whole: done }
    }
    throw refuse(404, 'Not found')
  }

  return {
    /** The preview's own controls: work that takes `slow` ms, machines that are `down`. */
    shape(next) {
      if (next.slow !== undefined) slow = next.slow
      if (next.down) down = new Set(next.down)
      if (next.write) { const at = find(next.machine, next.write); at.data = Buffer.from(next.content); at.at = now() }
    },
    async answer({ method, path, query, machine, raw }) {
      const route = path.replace(/^\/machine\/files\//, '')
      if (machine === 'old-vps') return { status: 403, body: { error: 'This is not available to your other devices.' } }
      if (down.has(machine)) return { status: 503, body: { error: 'The machine does not answer.' } }
      try {
        const body = route === 'upload' ? raw : raw.length ? JSON.parse(raw) : {}
        if (route === 'upload' && method === 'PUT' && slow) await new Promise((resolve) => { setTimeout(resolve, 150) })
        const answer = act(machine, method, route, query, body)
        return answer.bytes ? { status: 200, bytes: answer.bytes } : { status: 200, body: answer }
      } catch (err) {
        if (!err.status) throw err
        return { status: err.status, body: { error: err.message, ...(err.code ? { code: err.code } : {}) } }
      }
    },
  }
}
