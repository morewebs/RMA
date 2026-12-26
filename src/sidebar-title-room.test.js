import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const css = readFileSync(new URL('./sidebar.css', import.meta.url), 'utf8').replace(/\r\n/g, '\n')
const block = (selector) => {
  const start = css.indexOf(`\n${selector} {`)
  assert.ok(start >= 0, selector)
  return css.slice(start, css.indexOf('}', start))
}

// A title used to stop 54 px short of the row's end at all times, so the pin
// and the ⋯ could appear on hover without moving it, and truncated beside an
// empty gap. Now the row's padding never changes; the actions lay over the
// title's end, which fades out under them.
test('at rest a chat title runs to the row\'s end, and the row never changes width on hover', () => {
  assert.match(block('.app-frame:not(.is-mobile) .chat-item > .chat-row'), /padding-inline-end: 8px;/)
})

test('on hover the title fades out beneath the actions instead of reflowing', () => {
  const fade = block(".app-frame:not(.is-mobile) .chat-item:is(:hover, :has(:focus-visible), [data-menu-open='true']) > .chat-row:not(:has(> .chat-device)) > .chat-titles")
  assert.match(fade, /mask-image: linear-gradient\(to left, transparent calc\(2 \* var\(--sb-action-size\)/)
})

test('a row that names its device keeps room for the actions, so they never cover the name', () => {
  assert.match(block('.app-frame:not(.is-mobile) .chat-item:has(> .chat-row > .chat-device) > .chat-row'),
    /padding-inline-end: calc\(2 \* var\(--sb-action-size\) \+ 6px\);/)
})
