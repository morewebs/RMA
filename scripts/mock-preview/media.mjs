// Sample files for the `media` scenario: one chat where an agent shows every
// kind of card, names local and web files in a reply, and cites pages.

import { createHash } from 'node:crypto'
import { readFile } from 'node:fs/promises'

const VIDEO = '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'

/** Three seconds of a quiet tone. */
function tone() {
  const rate = 8000
  const samples = rate * 3
  const wav = Buffer.alloc(44 + samples)
  wav.write('RIFF', 0)
  wav.writeUInt32LE(36 + samples, 4)
  wav.write('WAVEfmt ', 8)
  wav.writeUInt32LE(16, 16)
  wav.writeUInt16LE(1, 20)
  wav.writeUInt16LE(1, 22)
  wav.writeUInt32LE(rate, 24)
  wav.writeUInt32LE(rate, 28)
  wav.writeUInt16LE(1, 32)
  wav.writeUInt16LE(8, 34)
  wav.write('data', 36)
  wav.writeUInt32LE(samples, 40)
  for (let i = 0; i < samples; i += 1) wav[44 + i] = 128 + Math.round(24 * Math.sin((i / rate) * 2 * Math.PI * 440))
  return wav
}

function pdf() {
  const words = 'BT /F1 24 Tf 72 700 Td (Sample report) Tj ET'
  const objects = [
    '<</Type/Catalog/Pages 2 0 R>>', '<</Type/Pages/Kids[3 0 R]/Count 1>>',
    '<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>',
    `<</Length ${words.length}>>stream\n${words}\nendstream`, '<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>',
  ]
  let out = '%PDF-1.4\n'
  const at = objects.map((object, i) => {
    const start = out.length
    out += `${i + 1} 0 obj${object}endobj\n`
    return start
  })
  const xref = out.length
  out += `xref\n0 6\n0000000000 65535 f \n${at.map((n) => `${String(n).padStart(10, '0')} 00000 n \n`).join('')}`
  return Buffer.from(`${out}trailer<</Size 6/Root 1 0 R>>\nstartxref\n${xref}\n%%EOF`)
}

const PAGE = `<h1>Sample page</h1><p>Drawn in a sandbox, with no network.</p><style>body{font:16px system-ui;padding:32px;background:#eef3fa;color:#172333}</style>
<p id="s">Scripts did not run.</p><script>document.getElementById('s').textContent = 'Scripts ran in the sandbox.'</script>`

const ARTIFACTS = {
  'media-doc': { kind: 'document', title: 'Launch notes', content: { markdown: '# Launch notes\n\nThe first release opens files, links and pictures in the chat.\n\n- Pictures\n- Sound and video\n- Sources' } },
  'media-page': { kind: 'page', title: 'Colour picker', content: { entry: 'index.html', files: { 'index.html': PAGE } } },
}

const PAGES = {
  'https://example.com/tides': { title: 'How tides work', description: 'The pull of the moon and the sun, and why some coasts see two high tides a day.' },
  'https://example.org/tables': { title: 'Tide tables', description: 'Times and heights for the week.' },
}

export async function createMockMedia() {
  const picture = await readFile(new URL('../../docs/assets/readme/hero.png', import.meta.url))
  const more = (name) => readFile(new URL(`../../docs/assets/readme/showcase-${name}.png`, import.meta.url))
  const [board, bots, machines, panes] = await Promise.all(['board', 'bots', 'machines', 'multipane'].map(more))
  const kept = new Map()
  const keep = (name, mime, bytes, more = {}) => {
    const blob = createHash('sha256').update(bytes).digest('hex')
    kept.set(blob, { mime, bytes })
    return { blob, mime, name, size: bytes.length, ...more }
  }
  const files = {
    'docs/report.md': ['text/markdown', '# Report\n\nEverything passed.\n\n| Check | Result |\n|---|---|\n| Build | ok |'],
    'src/app.js': ['text/plain', Array.from({ length: 60 }, (_, i) => `const line${i + 1} = ${i + 1}`).join('\n')],
  }
  const shots = { hero: keep('home.png', 'image/png', picture), board: keep('board.png', 'image/png', board), bots: keep('bots.png', 'image/png', bots), machines: keep('machines.png', 'image/png', machines), panes: keep('panes.png', 'image/png', panes) }
  const card = (media, caption) => ({ type: 'media', ...media, ...(caption ? { caption } : {}) })

  return {
    /** The events of the sample chat, in order. */
    script() {
      let call = 0
      const step = (name, input, output, extra = {}) => {
        call += 1
        return [
          { type: 'tool.started', name, turn: 1, call_id: `m${call}`, input },
          { type: 'tool.result', name, turn: 1, call_id: `m${call}`, output, is_error: false, ...extra },
        ]
      }
      const show = (input, shown) => step('mcp__openremote__show', input, 'The user sees it in the chat.', { shown: [shown] })
      const say = (id, text, extra = {}) => ({ type: 'message.added', message: { id, role: 'assistant', text, turn: 1, ...extra } })
      return [
        ...step('Bash', { command: 'npm run build' }, 'built'),
        ...step('mcp__openremote__browser_screenshot', { tab: 1 }, 'captured', {
          images: ['hero', 'board', 'bots', 'machines', 'panes'].map((name) => ({ blob: shots[name].blob, mime: 'image/png' })),
        }),
        say('media-1', 'The page builds. Here is how it looks, with the files you asked for.'),
        ...show({ screenshot: true }, card(shots.hero, 'The home page after the change')),
        say('media-1b', 'And the other three, side by side:'),
        ...show({ path: 'out/board.png' }, card(shots.board, 'The board')),
        ...show({ path: 'out/bots.png' }, card(shots.bots)),
        ...show({ path: 'out/demo.mp4' }, card(keep('demo.mp4', 'video/mp4', Buffer.from(VIDEO, 'base64')), 'The menu opening')),
        ...show({ path: 'out/tone.wav' }, card(keep('tone.wav', 'audio/wav', tone()))),
        ...show({ path: 'out/report.pdf' }, card(keep('report.pdf', 'application/pdf', pdf()))),
        ...show({ path: 'out/page.html' }, card(keep('page.html', 'text/html', Buffer.from(PAGE)))),
        ...show({ url: 'https://example.com/tides' }, { type: 'link', url: 'https://example.com/tides', caption: 'The page the figures come from' }),
        ...Object.entries(ARTIFACTS).flatMap(([id, { kind, title }]) =>
          step('mcp__openremote__artifact_create', { title }, 'created', { shown: [{ type: 'artifact', id, version: 1, title, kind }] })),
        ...step('WebFetch', { url: 'https://example.com/tides' }, 'Tides follow the moon.'),
        ...step('WebSearch', { query: 'tide tables' }, 'Tide tables - https://example.org/tables'),
        say('media-2', [
          'Tides follow [the moon and the sun](https://example.com/tides), and the times are in [this table](https://example.org/tables). [The first page](https://example.com/tides) also explains why some coasts see two a day. An address nobody opened: https://example.net/unread.',
          '![The machines](out/machines.png)\n![The panes](out/panes.png)',
          '![A chart on the web](https://example.com/chart.png)',
          'The details are in [the report](docs/report.md) and at [line 42 of the app](src/app.js:42). [A missing file](docs/none.md) says so.',
        ].join('\n\n'), { media: [{ ...shots.machines, source: 'out/machines.png' }, { ...shots.panes, source: 'out/panes.png' }] }),
      ]
    },
    /** The answer to a request this scenario knows, or null. */
    answer(path, params) {
      const blob = path.match(/\/blobs\/([a-f0-9]{64})$/)
      if (blob && kept.has(blob[1])) {
        const { mime, bytes } = kept.get(blob[1])
        const offset = Number(params.get('offset') ?? 0)
        const length = Number(params.get('length') ?? bytes.length)
        return { mime, bytes: bytes.subarray(offset, offset + length) }
      }
      if (path.endsWith('/file')) {
        const file = files[params.get('path')]
        return file ? { mime: file[0], bytes: Buffer.from(file[1]) } : { error: 'There is no such file in this chat’s folder.', code: 404 }
      }
      if (path === '/link-preview') {
        const url = params.get('url')
        return PAGES[url] ? { body: { url, site: new URL(url).hostname, ...PAGES[url] } } : { error: 'The site took too long to answer.', code: 502 }
      }
      if (path === '/link-picture') return { mime: 'image/png', bytes: board }
      if (path === '/artifacts') return { body: { artifacts: Object.entries(ARTIFACTS).map(([id, { kind, title }]) => ({ id, kind, title, current_version: 1 })) } }
      const artifact = path.match(/^\/artifacts\/([^/]+)(\/versions)?$/)
      if (artifact && ARTIFACTS[artifact[1]]) {
        if (artifact[2]) return { body: { versions: [] } }
        const { kind, title, content } = ARTIFACTS[artifact[1]]
        return { body: { artifact: { meta: { id: artifact[1], kind, title, current_version: 1 }, content }, page_on_click: false } }
      }
      return null
    },
  }
}
