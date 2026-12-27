import assert from 'node:assert/strict'
import test from 'node:test'
import { cardLine, cardPlacer, cardsOf, fileAddress, isArtifactTool, isShowTool, linesAround, mediaKind, mediaWord, picturesOf, runsOf, sizeLabel } from './chat-shown.js'

const media = (name, mime = 'image/png', more = {}) => ({ type: 'media', blob: `blob-${name}`, mime, name, size: 1, ...more })
const artifact = (id, version, more = {}) => ({ type: 'artifact', id, version, title: id, kind: 'page', ...more })
const step = (id, more = {}) => ({ kind: 'tool', id, name: 'x', result: 'ok', ...more })

test('only the agent\'s own show and artifact tools are read as such, by any App\'s name for them', () => {
  for (const name of ['show', 'mcp__openremote__show', 'openremote.show', 'openremote/show', 'openremote_show']) assert.equal(isShowTool(name), true, name)
  for (const name of ['mcp__other__show', 'show_file', 'slideshow', undefined, null]) assert.equal(isShowTool(name), false, String(name))
  assert.equal(isArtifactTool('mcp__openremote__artifact_create'), 'create')
  assert.equal(isArtifactTool('artifact_edit'), 'edit')
  assert.equal(isArtifactTool('mcp__openremote__artifact_read'), null)
  assert.equal(isArtifactTool('mcp__other__artifact_create'), null)
})

test('a card this build does not know, or cannot open safely, is left out', () => {
  const good = [media('a'), { type: 'link', url: 'https://example.com/' }, artifact('one', 1)]
  const bad = [
    { type: 'hologram', id: 'x' }, null, { type: 'media', mime: 'image/png' },
    { type: 'link', url: 'javascript:alert(1)' }, { type: 'link', url: 'file:///etc/passwd' }, { type: 'link' }, { type: 'artifact' },
  ]
  assert.deepEqual(cardsOf(step('s', { shown: [...good, ...bad] })), good)
  assert.deepEqual(cardsOf(step('s')), [])
  assert.deepEqual(cardsOf({ kind: 'message', shown: good }), [])
})

test('an artifact changed again in a turn keeps its one place and takes the new version', () => {
  const place = cardPlacer()
  const [first] = place(step('a', { shown: [artifact('page', 1, { caption: 'First look' })] }))
  assert.deepEqual(place(step('b', { shown: [artifact('page', 2, { title: 'Renamed' })] })), [])
  assert.equal(first.version, 2)
  assert.equal(first.title, 'Renamed')
  assert.equal(first.caption, 'First look')
  place(null)
  assert.equal(place(step('c', { shown: [artifact('page', 3)] })).length, 1, 'the next turn places it anew')
  assert.equal(first.version, 2)
})

test('placing cards leaves the stored step as it was', () => {
  const stored = step('a', { shown: [artifact('page', 1)] })
  const place = cardPlacer()
  place(stored)
  place(step('b', { shown: [artifact('page', 2)] }))
  assert.equal(stored.shown[0].version, 1)
})

test('files are named by what they are and how big they are', () => {
  assert.deepEqual(['image/webp', 'audio/mpeg', 'video/mp4', 'text/html'].map(mediaKind), ['picture', 'audio', 'video', 'document'])
  assert.deepEqual(['application/pdf', 'text/html', 'image/png', 'application/zip'].map(mediaWord), ['PDF', 'Web page', 'Picture', 'File'])
  assert.deepEqual([0, undefined, 12, 2048, 1024 * 1024, 2.5 * 1024 * 1024].map(sizeLabel), ['', '', '12 B', '2 KB', '1 MB', '2.5 MB'])
})

test('a copy of the chat carries each card in words', () => {
  assert.equal(cardLine(media('home.png', 'image/png', { caption: 'The home page' })), '[Picture: home.png] The home page')
  assert.equal(cardLine({ type: 'link', url: 'https://example.com/a' }), '[Link: https://example.com/a]')
  assert.equal(cardLine(artifact('Notes', 1)), '[Artifact: Notes]')
})

test('a file reference gives up its line, and a drive letter is not a file', () => {
  assert.deepEqual(fileAddress('src/a.js'), { path: 'src/a.js', line: null })
  assert.deepEqual(fileAddress('src/a.js:12'), { path: 'src/a.js', line: 12 })
  assert.deepEqual(fileAddress('src/a.js:12:4'), { path: 'src/a.js', line: 12 })
  assert.deepEqual(fileAddress('src/a.js:12-20'), { path: 'src/a.js', line: 12 })
  assert.deepEqual(fileAddress('src/a.js#L12-L20'), { path: 'src/a.js', line: 12 })
  assert.deepEqual(fileAddress('C:\\work\\a.js:7'), { path: 'C:\\work\\a.js', line: 7 })
  assert.deepEqual(fileAddress('C:12'), { path: 'C:12', line: null })
})

test('a long text opens around the line asked for', () => {
  const text = Array.from({ length: 100 }, (_, i) => `l${i + 1}`).join('\r\n')
  assert.deepEqual(linesAround(`${text}\n`, null, 10), { lines: ['l1', 'l2', 'l3', 'l4', 'l5', 'l6', 'l7', 'l8', 'l9', 'l10'], from: 1, total: 100 })
  const middle = linesAround(text, 50, 10)
  assert.equal(middle.from, 45)
  assert.ok(middle.lines.includes('l50'))
  const end = linesAround(text, 100, 10)
  assert.equal(end.from, 91)
  assert.equal(end.lines.at(-1), 'l100')
  assert.equal(linesAround(text, 5000, 10).from, 91, 'a line past the end shows the end')
})

test('the pictures of a run of steps come once each, without those already shown', () => {
  const shot = (blob) => ({ blob, mime: 'image/png' })
  assert.deepEqual(picturesOf([
    step('a', { images: [shot('1'), shot('2')] }), { kind: 'reasoning', id: 'r' },
    step('b', { images: [shot('2')] }), step('c', { images: [shot('3')], shown: [media('c')] }),
  ]).map((image) => image.blob), ['1', '2'])
  assert.deepEqual(picturesOf(undefined), [])
})

test('neighbouring tiles share a run, everything else stands alone and in order', () => {
  const runs = runsOf(['p1', 'p2', 'f1', 'f2', 'p3'], (item) => item.startsWith('p'))
  assert.deepEqual(runs.map((run) => [run.tiles, run.items]), [[true, ['p1', 'p2']], [false, ['f1']], [false, ['f2']], [true, ['p3']]])
})
