import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { FEATURE_SETTINGS } from '../../settings-search.js'

const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8')

test('each main shell watches for news and a pop-out reports what it shows', () => {
  for (const shell of ['../../App.jsx', '../../web/WebShell.jsx']) {
    assert.match(read(shell), /<NotifyWatcher visible=\{popup \? '' : watchKey\} onOpenChat=/, shell)
  }
  assert.match(read('../../ChatWindowShell.jsx'), /useLookingPresence\(activeChatId/)
})

test('plugin notes and notifications share one stack', () => {
  const host = read('../../plugins-host.jsx')
  assert.match(host, /toastStore\.push\(\{ kind: 'plugin'/)
  assert.match(host, /<Toasts \/>/)
  assert.doesNotMatch(host, /plg-toast/)
})

test('the stack floats over the page and honours both reduced-motion switches', () => {
  const css = read('../../toasts.css')
  assert.match(css, /\.tst-stack \{[^}]*position: fixed/)
  const motion = css.slice(css.indexOf('@media (prefers-reduced-motion: no-preference)'))
  assert.match(motion, /html:not\(\[data-reduce-motion\]\) \.tst-slot/)
  assert.match(motion, /html:not\(\[data-reduce-motion\]\) \.tst-card/)
  assert.doesNotMatch(css.slice(0, css.indexOf('@media (prefers-reduced-motion')), /transition|animation/)
})

test('Settings has a Notifications tab with only the kinds that are sent', () => {
  assert.equal(FEATURE_SETTINGS.owners.get('notify'), 'notify')
  assert.match(read('./Settings.jsx'), /KINDS\.filter\(\(kind\) => kind\.listed\)/)
})
