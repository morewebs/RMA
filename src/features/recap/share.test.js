import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import {
  SHARE_H, SHARE_W, copyShareImage, drawShareImage, shareBadges, shareFileName, shareStats,
  shareAssets,
} from './share.js'

const summary = {
  weekStart: new Date(2026, 11, 7),
  weekEnd: new Date(2026, 11, 13, 23, 59, 59),
  totalMinutes: 825, turnCount: 6, filesChanged: 31, linesAdded: 1217, linesRemoved: 312,
  commandsRun: 54, questions: 11, permissionsAllowed: 4, permissionsDenied: 1,
  topAppId: 'claude', topApp: 'Claude Code', topProject: 'rma', busiestDay: 'Monday', longestTurnMinutes: 300,
}
const quiet = { ...summary, commandsRun: 0, linesAdded: 0, linesRemoved: 0, permissionsAllowed: 0, permissionsDenied: 0, longestTurnMinutes: 1 }
const tokens = { canvas: 'c', ink: 'i', muted: 'm', accent: 'a', green: 'g', red: 'r', badge: 'b', line: 'l' }

function fakeContext(charWidth = 10) {
  const calls = { text: [], rects: [], images: [] }
  return {
    calls,
    font: '', fillStyle: '', textAlign: '', textBaseline: '',
    measureText(text) { return { width: [...text].length * charWidth * (Number.parseFloat(this.font.split(' ')[1]) / 20) } },
    fillText(text, x, y) { calls.text.push({ text, x, y, font: this.font, fill: this.fillStyle, align: this.textAlign }) },
    fillRect(x, y, w, h) { calls.rects.push({ x, y, w, h, fill: this.fillStyle }) },
    drawImage(image, x, y, w, h) { calls.images.push({ image, x, y, w, h }) },
    beginPath() {}, moveTo() {}, arcTo() {}, closePath() {}, fill() {},
  }
}

const words = (context) => context.calls.text.map((call) => call.text)
// Captions are drawn letter by letter, so they are read back as one run.
const joined = (context) => words(context).join('')

test('the badges come in one order, and only those with something to say', () => {
  assert.deepEqual(shareBadges(summary).map(([label]) => label), ['Top App', 'Top project', 'Busiest day', 'Longest turn'])
  assert.deepEqual(shareBadges(summary, { hideProjects: true }).map(([label]) => label), ['Top App', 'Busiest day', 'Longest turn'])
  assert.deepEqual(shareBadges(quiet).map(([label]) => label), ['Top App', 'Top project', 'Busiest day'])
})

test('commands take a column only when there were any', () => {
  assert.deepEqual(shareStats(summary).map(([value]) => value), ['6', '31', '54'])
  assert.deepEqual(shareStats(quiet).map(([, label]) => label), ['TURNS', 'FILES'])
})

test('a full week draws the headline, lines, decisions and footer', () => {
  const context = fakeContext()
  drawShareImage(context, summary, { tokens })
  for (const text of ['RMA', 'Week in review', '13h 45m', '+1,217', '−312', 'Approved', 'Denied', 'rma', 'RMA · rma.moreweb.space']) {
    assert.ok(words(context).includes(text), text)
  }
  assert.ok(joined(context).includes('TIME APPS WORKED'))
  const footer = context.calls.text.find((call) => call.text.startsWith('RMA ·'))
  assert.equal(footer.y, SHARE_H - 84)
  assert.deepEqual(context.calls.rects[0], { x: 0, y: 0, w: SHARE_W, h: SHARE_H, fill: 'c' })
  // Two dividers between three columns.
  assert.equal(context.calls.rects.filter((rect) => rect.w === 1).length, 2)
})

test('a hidden project is nowhere in the image, and a quiet week has no empty rows', () => {
  const context = fakeContext()
  drawShareImage(context, quiet, { tokens, hideProjects: true })
  for (const text of ['rma', 'Top project', 'Approved', 'Denied', 'Longest turn']) assert.ok(!words(context).includes(text), text)
  assert.ok(!words(context).some((text) => text.startsWith('+') || text.startsWith('−')))
})

test('the block is centred above the footer and never closer than 40 px to the top', () => {
  const mark = {}
  const short = fakeContext()
  drawShareImage(short, quiet, { tokens, mark })
  const full = fakeContext()
  drawShareImage(full, summary, { tokens, mark })
  assert.ok(full.calls.images[0].y >= 40)
  assert.ok(short.calls.images[0].y > full.calls.images[0].y)
  assert.deepEqual([full.calls.images[0].w, full.calls.images[0].h], [200, 200])
})

test('long values shrink or are cut, and joined scripts are drawn whole', () => {
  const context = fakeContext(20)
  drawShareImage(context, { ...summary, topProject: 'a-very-long-project-folder-name-that-cannot-fit-beside-its-label'.repeat(2) }, { tokens })
  const project = context.calls.text.find((call) => call.text.startsWith('a-very'))
  assert.ok(project.text.endsWith('…'))
  const joinedCaption = fakeContext()
  drawShareImage(joinedCaption, summary, { tokens, translate: (key) => (key === 'TIME APPS WORKED' ? 'وقت العمل' : key) })
  assert.ok(words(joinedCaption).includes('وقت العمل'))
})

test('the file is named for the week and nothing path-like gets through', () => {
  assert.equal(shareFileName('2026-12-07'), 'RMA week in review 2026-12-07.png')
  assert.equal(shareFileName('../../x'), 'RMA week in review.png')
  assert.equal(shareFileName(), 'RMA week in review.png')
})

test('copying says whether the picture reached the clipboard', async () => {
  const written = []
  class Item { constructor(parts) { this.parts = parts } }
  const canvas = { toBlob: (done) => done('png-bytes') }
  assert.equal(await copyShareImage(canvas, { clipboard: { write: async (items) => written.push(...items) }, Item }), true)
  assert.equal(await written[0].parts['image/png'], 'png-bytes')
  assert.equal(await copyShareImage(canvas, { clipboard: { write: async () => { throw new Error('denied') } }, Item }), false)
  assert.equal(await copyShareImage(canvas, { clipboard: null, Item }), false)
})

test('the panel keeps its status slot and the image keeps to RMA tokens', () => {
  const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')
  assert.doesNotMatch(read('./share.js'), /#[0-9a-fA-F]{6}\b|rgba?\(|Coucou Sans/)
  const panel = read('./SharePanel.jsx')
  assert.match(panel, /<Toggle/)
  assert.match(panel, /className="wr-share-status" role="status"/)
  assert.match(panel, /usePrivacyMode\(\)/)
  assert.match(panel, /!hasTauri/)
  assert.doesNotMatch(panel, /type="checkbox"|<select|\u2014/)
  assert.match(read('./recap.css'), /\.wr-share-status \{[^}]*min-block-size/)
  assert.match(read('./WeekReview.jsx'), /<ShareDialog/)
})

test('a font that will not load leaves the marks in the picture', async () => {
  const fonts = [Promise.reject(new Error('network')), Promise.resolve([])]
  assert.deepEqual(await shareAssets([Promise.resolve('rma'), null], fonts), ['rma', null])
})
