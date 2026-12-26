import assert from 'node:assert/strict'
import test from 'node:test'
import { excerptOf, fold, plainLine, rankText, wanted } from './text-match.js'

const rank = (typed, text) => rankText(wanted(typed), fold(plainLine(text)))
const excerpt = (typed, text) => excerptOf(wanted(typed), plainLine(text))

test('a whole word comes before the start of one, and that before the middle', () => {
  assert.equal(rank('foot', 'On foot.'), 0)
  assert.equal(rank('foot', 'The footer'), 1)
  assert.equal(rank('map tile', 'Tiles of the map'), 2)
  assert.equal(rank('foot', 'Barefoot'), 3)
  assert.equal(rank('foot map', 'Barefoot on the map'), 4)
  assert.equal(rank('foot', 'Saved shortcut for an action this build no longer has'), null)
  assert.equal(wanted('a', 2), null)
  assert.equal(wanted(' \u200c '), null)
})

test('Persian and Arabic are found however they were typed', () => {
  assert.equal(rank('يک کتاب', 'یك كتاب خوب'), 0)
  assert.equal(rank('میخواهم', 'من می\u200cخواهم'), 0)
  assert.equal(rank('می\u200cخواهم', 'من میخواهم'), 0)
  assert.equal(rank('سلام', 'سَـلام'), 0)
  assert.equal(rank('۱۴۰۵', 'سال 1405'), 0)
  assert.equal(rank('cafe', 'Café'), 0)
})

test('the match is marked in the letters it was written with', () => {
  assert.deepEqual(excerpt('کتابها', 'این كتاب\u200cها را بخوان'), ['این ', 'كتاب\u200cها', ' را بخوان'])
  assert.deepEqual(excerpt('map', 'The **map** and the maps'), ['The ', 'map', ' and the ', 'map', 's'])
  assert.deepEqual(excerpt('strasse', 'Straße 5'), ['', 'Straße', ' 5'])
  assert.deepEqual(excerpt('ab bc', 'abc'), ['', 'abc', ''])
  const pieces = excerpt('needle', `${'before '.repeat(40)}the needle ${'after '.repeat(80)}`)
  assert.equal(pieces[1], 'needle')
  assert.match(pieces[0], /^…before .* the $/)
  assert.match(pieces[2], / after…$/)
  assert.ok(pieces.join('').length < 200)
})
