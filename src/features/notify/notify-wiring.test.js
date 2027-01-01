import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { FEATURE_SETTINGS } from '../../settings-search.js'

const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8')

test('each main shell watches for news and a pop-out reports what it shows', () => {
  for (const shell of ['../../App.jsx', '../../web/WebShell.jsx']) {
    assert.match(read(shell), /<NotifyWatcher visible=\{popup \? '' : watchKey\} marked=\{[^\n]+\} onOpenChat=/, shell)
    assert.match(read(shell), /chatsInView=\{popup \? '' : watchKey\}/, shell)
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
  const page = read('./Settings.jsx')
  assert.match(page, /KINDS\.filter\(\(kind\) => kind\.listed\)/)
  // A column where there is a way to tell: no desktop notes in a browser, no sound on a phone.
  assert.match(page, /systemAvailable && \{\s*id: 'os'/)
  assert.match(page, /!isMobile && \{ id: 'sound'/)
})

test('a card that leaves by itself leaves its count in the bar', () => {
  assert.match(read('./NotifyWatcher.jsx'), /request && counted\.current && \{ sticky: false, duration: REQUEST_CARD_MS \}/)
  for (const bar of ['../../TitleBar.jsx', '../../web/WebTitleBar.jsx', '../../phone/PhoneHeader.jsx']) {
    assert.equal(read(bar).match(/<NeedsYouMark visible=\{chatsInView\} \/>/g)?.length, 1, bar)
  }
  assert.match(read('../../Sidebar.jsx'), /useVisibleRequests\(listRef, open && !botSlot,/)
})

test('a focused window keeps its record fresh', () => {
  assert.match(read('./NotifyWatcher.jsx'), /setInterval\(presence\.publish, BEAT_MS\)[\s\S]*clearInterval/)
})

test('coming back to a chat takes its card away', () => {
  assert.match(read('./NotifyWatcher.jsx'), /presence\.publish\(\)\s+\/\/[^\n]*\s+if \(!document\.hidden\) presence\.changed\(\)/)
  assert.match(read('./notify.js'), /presence\.onShown\(/)
})

test('a second plugin host, as a phone nests one, draws no second stack', () => {
  assert.match(read('../../plugins-host.jsx'), /const outer = useContext\(PluginContext\)[\s\S]*\{!outer && <Toasts \/>\}/)
})

test('quiet hours are offered only where there is a sound to quiet', () => {
  const rows = FEATURE_SETTINGS.sections.filter((section) => section.id.startsWith('notify'))
  assert.deepEqual(rows.map((section) => [section.id, section.phone]), [['notify', true], ['notify-quiet', false]])
  assert.ok(rows.every((section) => section.group === 'notifications'))
})
