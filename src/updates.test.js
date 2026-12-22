// The look for a newer release: when it is due (every two hours, and a look
// soon after launch), that it never runs twice inside the two hours however
// often the schedule asks, that it waits until the app has come up, that "off"
// means no look at all, and what the top bar and its confirmation say. The
// clock, the timers and the storage are handed in, so the two hours are driven
// here rather than waited out.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { ASK_AGAIN, CHECK_INTERVAL, FIRST_TICK, OLD_SWITCH_KEY, SNOOZE, TICK, createUpdatePrefs, due, headline, shouldAnnounce } from './update-schedule.js'
import { cardModel, installError, mayOffer } from './update-card.js'
import {
  confirmCopy,
  installCommand,
  startUpdateChecks,
  postponeUpdate,
  updateState,
  updateBadge,
  aboutUpdateStatus,
} from './updates.js'

const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8')

const HOUR = 3600 * 1000
const DAY = 24 * HOUR

test('About only reports up to date after a successful enabled check', () => {
  assert.equal(aboutUpdateStatus({}), 'checking')
  assert.equal(aboutUpdateStatus({ enabled: true, checkedAt: 100 }), 'current')
  assert.equal(aboutUpdateStatus({ enabled: false, checkedAt: 100 }), 'unavailable')
  assert.equal(aboutUpdateStatus({ enabled: true, checkedAt: 100, error: 'offline' }), 'error')
})

test('About reflects live checking, offers and installation ahead of an older result', () => {
  const available = { version: '0.7.0', can_install: true }
  assert.equal(aboutUpdateStatus({ enabled: true, available, checkedAt: 100 }), 'available')
  assert.equal(aboutUpdateStatus({ enabled: true, available, checking: true, checkedAt: 100 }), 'checking')
  assert.equal(aboutUpdateStatus({ enabled: true, available, installing: true }), 'installing')
  assert.equal(aboutUpdateStatus({ enabled: false, available, checkedAt: 100 }), 'unavailable')
})

// A clock and timers the test moves by hand.
function world({ now = 1_000_000_000_000, stored = {} } = {}) {
  const store = new Map(Object.entries(stored))
  const timers = []
  const w = {
    now,
    looks: 0,
    lookAt: [],
    storage: {
      getItem: (k) => (store.has(k) ? store.get(k) : null),
      setItem: (k, v) => store.set(k, String(v)),
      removeItem: (k) => store.delete(k),
    },
    store,
    timers: {
      setTimeout: (fn, ms) => {
        const t = { fn, at: w.now + ms, every: 0 }
        timers.push(t)
        return t
      },
      setInterval: (fn, ms) => {
        const t = { fn, at: w.now + ms, every: ms }
        timers.push(t)
        return t
      },
      clearTimeout: (t) => (t.dead = true),
      clearInterval: (t) => (t.dead = true),
    },
    // Move the clock forward, firing every timer that falls due on the way.
    advance(ms) {
      const end = w.now + ms
      for (;;) {
        const next = timers.filter((t) => !t.dead && t.at <= end).sort((a, b) => a.at - b.at)[0]
        if (!next) break
        w.now = next.at
        if (next.every) next.at += next.every
        else next.dead = true
        next.fn()
      }
      w.now = end
    },
  }
  return w
}

const memory = (stored) => {
  const w = world({ stored })
  return { w, store: createUpdatePrefs(w.storage) }
}

const start = (w, store, extra = {}) =>
  startUpdateChecks({
    enabled: true,
    timers: w.timers,
    store,
    now: () => w.now,
    check: () => {
      w.looks += 1
      w.lookAt.push(w.now)
      store.write({ lastCheck: w.now })
    },
    offer: (kind) => w.asked.push(kind),
    ...extra,
  })

const offer = { version: '0.6.0', notes: null, date: null, page: 'https://example.test/releases/v0.6.0', can_install: true, ready: false }

test('a time is due after its interval, or when the clock went back', () => {
  const now = 10 * DAY
  assert.equal(due(0, now, CHECK_INTERVAL), true, 'never')
  assert.equal(due(NaN, now, CHECK_INTERVAL), true)
  assert.equal(due(now - CHECK_INTERVAL + 1, now, CHECK_INTERVAL), false)
  assert.equal(due(now - CHECK_INTERVAL, now, CHECK_INTERVAL), true)
  assert.equal(due(now + 1, now, CHECK_INTERVAL), true, 'a clock set back')
})

test('the timings are thirty seconds, one hour, six hours and a day', () => {
  assert.deepEqual([FIRST_TICK, TICK, CHECK_INTERVAL, SNOOZE, ASK_AGAIN], [30_000, HOUR, 6 * HOUR, DAY, DAY])
})

test('nothing is looked for before the person answers, and the question returns after a day', () => {
  const { w, store } = memory()
  w.asked = []
  start(w, store, { offer: (kind) => { w.asked.push(w.now); store.write({ askedAt: w.now }); assert.equal(kind, 'ask') } })
  w.advance(FIRST_TICK - 1)
  assert.equal(w.asked.length, 0)
  w.advance(1)
  assert.equal(w.asked.length, 1)
  w.advance(DAY)
  assert.equal(w.asked.length, 1, 'a day must have passed, not just been reached')
  w.advance(TICK)
  assert.equal(w.asked.length, 2)
  assert.equal(w.looks, 0)
})

test('after a yes it looks at launch and then every six hours', () => {
  const { w, store } = memory()
  w.asked = []
  store.write({ consent: true, lastCheck: w.now - HOUR })
  start(w, store)
  w.advance(FIRST_TICK)
  assert.equal(w.looks, 1, 'a launch looks, whatever the last look was')
  w.advance(CHECK_INTERVAL - TICK)
  assert.equal(w.looks, 1)
  w.advance(TICK)
  assert.equal(w.looks, 2)
})

test('after a no it never looks, and a phone or browser never ticks', () => {
  const { w, store } = memory()
  w.asked = []
  store.write({ consent: false })
  start(w, store)
  w.advance(DAY * 3)
  assert.deepEqual([w.looks, w.asked.length], [0, 0])
  const other = memory()
  start(other.w, other.store, { enabled: false })
  other.w.advance(DAY)
  assert.equal(other.w.looks, 0)
})

test('a switch the person had set carries over; an untouched one is asked', () => {
  for (const [old, consent] of [['on', true], ['off', false]]) {
    const { w, store } = memory({ [OLD_SWITCH_KEY]: old })
    store.migrate()
    assert.equal(store.read().consent, consent)
    assert.equal(w.storage.getItem(OLD_SWITCH_KEY), null)
  }
  const { store } = memory()
  store.migrate()
  assert.equal(store.read().consent, null)
})

test('storage that refuses keeps the answer for this run', () => {
  const store = createUpdatePrefs({ getItem: () => { throw new Error('blocked') }, setItem: () => { throw new Error('blocked') } })
  assert.equal(store.read().consent, null)
  store.write({ consent: true })
  assert.equal(store.read().consent, true)
})

test('a version is announced once a day, and another version at once', () => {
  const prefs = { snoozedVersion: '0.7.0', snoozedAt: 5 * DAY }
  assert.equal(shouldAnnounce(prefs, '0.7.0', 6 * DAY - 1), false)
  assert.equal(shouldAnnounce(prefs, '0.7.0', 6 * DAY), true)
  assert.equal(shouldAnnounce(prefs, '0.7.1', 5 * DAY), true)
  assert.equal(shouldAnnounce(prefs, undefined, 5 * DAY), false)
})

test('the headline is the first bullet under What or New', () => {
  assert.equal(headline('## New in 0.7\n\n- **Faster chats.** More words.'), 'Faster chats.')
  assert.equal(headline("## what's changed\n* plain *words*\n"), 'plain words')
  const long = 'x'.repeat(71)
  assert.equal(headline(`## What\n- ${long}`), `${'x'.repeat(68)}…`)
  assert.equal(headline(`## What\n- ${'x'.repeat(70)}`), 'x'.repeat(70))
  assert.equal(headline('## Fixes\n- no'), null)
  assert.equal(headline('## What\n\n## Downloads\n- file'), null)
  assert.equal(headline(null), null)
})

test('an offer never covers a request, and waits for a free window unless asked for', () => {
  assert.equal(mayOffer({ offer: 'show', pendingDecision: true }), false)
  assert.equal(mayOffer({ offer: 'show', busy: true }), true)
  assert.equal(mayOffer({ offer: 'announce', busy: true }), false)
  assert.equal(mayOffer({ offer: 'ask' }), true)
  assert.equal(mayOffer({ offer: null }), false)
})

test('the card has the buttons of its state', () => {
  const ids = (more) => cardModel({ offer: 'announce', available: offer, ...more }).buttons.map((button) => button.id)
  assert.deepEqual(cardModel({ offer: 'ask' }).buttons.map((button) => button.id), ['yes', 'no'])
  assert.deepEqual(ids(), ['install', 'page', 'later'])
  assert.deepEqual(ids({ available: { ...offer, can_install: false } }), ['page', 'later'])
  assert.deepEqual(ids({ error: 'No.' }), ['page', 'dismiss'])
  assert.deepEqual(ids({ installing: true }), [])
  assert.equal(cardModel({ offer: 'show', available: offer, runningChats: 2 }).chats, '2 chats are running. They stop while RMA restarts.')
  assert.equal(cardModel({ offer: 'announce' }), null)
})

test('the schedule starts with the console, and the look sends nothing of its own', () => {
  // main.jsx is where the console boots; the schedule starts there once.
  assert.match(read('./main.jsx'), /startUpdateChecks\(\)/)
  // The console only invokes the shell's commands: no fetch of its own, no
  // id, no count. What reaches the network is the updater plugin's request.
  const src = read('./updates.js')
  assert.doesNotMatch(src, /\bfetch\(/)
  assert.match(src, /'update_check'/)
  assert.match(src, /'update_install'/)
  assert.match(src, /'update_open_page'/)
})

test('the console, the shell and the capability agree on the two commands', () => {
  const build = read('../src-tauri/build.rs')
  const declared = [...build.matchAll(/"([a-z_]+)"/g)].map((m) => m[1])
  for (const command of ['update_check', 'update_install']) {
    assert.ok(declared.includes(command), `${command} is declared to Tauri`)
  }
  const caps = JSON.parse(read('../src-tauri/capabilities/default.json'))
  for (const permission of ['allow-update-check', 'allow-update-install']) {
    assert.ok(caps.permissions.includes(permission), `${permission} is granted to the console`)
  }
  // The plugin's own commands are not granted: the webview reaches updates
  // only through the shell's two, which check the build is switched on first.
  assert.ok(!caps.permissions.some((p) => p.startsWith('updater:')), 'no updater: permission')
})

test('the updater verifies against the config key and reads only this project\'s releases', () => {
  const conf = JSON.parse(read('../src-tauri/tauri.conf.json'))
  const updater = conf.plugins?.updater
  assert.ok(updater, 'plugins.updater is configured')
  assert.equal(typeof updater.pubkey, 'string', 'the public key lives in the config')
  assert.deepEqual(updater.endpoints, [
    'https://github.com/morewebs/RMA/releases/latest/download/latest.json',
  ])
  assert.equal(updater.dangerousInsecureTransportProtocol, undefined, 'https only')
  // No private key, ever: not in the config, not anywhere in the shell.
  assert.doesNotMatch(read('../src-tauri/tauri.conf.json'), /PRIVATE KEY|secret key/i)
})

test('Settings draws the rows, and the search can land on them', () => {
  const row = read('./UpdatesRow.jsx')
  assert.match(row, /data-stg="install-updates"/)
  assert.match(row, /data-stg="install-updates-auto"/)
  assert.match(row, /errorCopy\(/, 'a failed look reads in the console voice')
  const search = read('./settings-search.js')
  assert.match(search, /row\('install-updates', 'this-install',/)
  assert.match(search, /row\('install-updates-auto', 'this-install',/)
  const view = read('./SettingsView.jsx')
  assert.match(view, /<UpdatesRow \/>/)
  // Desktop shell only: a phone and a browser tab have no installer, so the row
  // is not drawn there and the search does not offer it.
  assert.match(view, /\{!isMobile && hasTauri && <UpdatesRow \/>\}/)
  assert.match(view, /if \(isMobile \|\| !hasTauri\) \{\s*keys\.add\('install-updates'\)\s*keys\.add\('install-updates-auto'\)/)
})

test('only an explicit can_install installs; anything else opens the release page', () => {
  assert.equal(installCommand({ ...offer, can_install: true }), 'update_install')
  assert.equal(installCommand({ ...offer, can_install: false }), 'update_open_page')
  assert.equal(installCommand({ version: '0.6.0' }), 'update_open_page', 'no flag, no install')
  assert.equal(installCommand(null), 'update_open_page', 'nothing offered')
})

test('the badge shows only for an update on a build with updates switched on', () => {
  assert.deepEqual(updateBadge({ available: null, enabled: true, installing: false, runningChats: 0 }), {
    show: false,
    tone: 'blue',
    label: 'Update Available',
    runningChats: 0,
  }, 'no update: nothing shown')
  assert.equal(updateBadge({ available: offer, enabled: false, installing: false, runningChats: 0 }).show, false, 'disabled build: nothing shown')
  assert.equal(updateBadge({ available: offer, enabled: false, runningChats: 3 }).show, false, 'disabled build stays hidden with chats running')
  assert.equal(updateBadge().show, false, 'no arguments: nothing shown')
})

test('running chats make the badge red; an idle computer keeps it blue', () => {
  assert.deepEqual(updateBadge({ available: offer, enabled: true, installing: false, runningChats: 2 }), {
    show: true,
    tone: 'red',
    label: 'Update Available',
    runningChats: 2,
  }, 'running chats: red')
  assert.deepEqual(updateBadge({ available: offer, enabled: true, installing: false, runningChats: 0 }), {
    show: true,
    tone: 'blue',
    label: 'Update Available',
    runningChats: 0,
  }, 'idle: blue')
  assert.equal(updateBadge({ available: offer, enabled: true, runningChats: 1 }).tone, 'red', 'one chat is enough')
  assert.equal(updateBadge({ available: offer, enabled: true, runningChats: -1 }).tone, 'blue', 'a negative count is no chat')
  assert.equal(updateBadge({ available: offer, enabled: true, runningChats: NaN }).runningChats, 0, 'a broken count is no chat')
})

test('the badge hides while an install runs, since the app is about to restart', () => {
  assert.equal(updateBadge({ available: offer, enabled: true, installing: true, runningChats: 0 }).show, false)
})

test('the built-in install confirmation says the app restarts, and warns about running chats', () => {
  assert.deepEqual(confirmCopy({ available: offer, runningChats: 0, canInstall: true }), {
    title: 'RMA 0.6.0 is ready',
    body: ['The app restarts to install it.'],
    warning: null,
    primary: 'Install and restart',
    danger: false,
    secondary: 'Not now',
  })
  const one = confirmCopy({ available: offer, runningChats: 1, canInstall: true })
  assert.equal(one.warning, '1 running chat will stop when the app restarts.')
  assert.equal(one.danger, true, 'the primary button is the danger one')
  assert.equal(one.primary, 'Install and restart')
  const three = confirmCopy({ available: offer, runningChats: 3, canInstall: true })
  assert.equal(three.warning, '3 running chats will stop when the app restarts.')
  assert.equal(three.title, 'RMA 0.6.0 is ready')
})

test('the confirmation for Linux links to the release page, and says when chats stop', () => {
  const idle = confirmCopy({ available: offer, runningChats: 0, canInstall: false })
  assert.equal(idle.title, 'RMA 0.6.0 is on the release page')
  assert.equal(idle.primary, 'Open release page')
  assert.equal(idle.warning, null)
  assert.equal(idle.danger, false)
  assert.equal(idle.body.length, 1)
  // Opening a page stops nothing. The only restart that can stop a chat on
  // Linux is the one the user makes after installing by hand, so the warning
  // names that restart rather than claiming the link stops them.
  const busy = confirmCopy({ available: offer, runningChats: 2, canInstall: false })
  assert.equal(busy.warning, '2 running chats will stop when you restart RMA after installing.')
  assert.equal(busy.danger, true)
  assert.equal(busy.primary, 'Open release page')
  assert.equal(confirmCopy({ available: offer, runningChats: 1, canInstall: false }).warning, '1 running chat will stop when you restart RMA after installing.')
})

test('the copy has no em dashes', () => {
  const copies = [
    confirmCopy({ available: offer, runningChats: 0, canInstall: true }),
    confirmCopy({ available: offer, runningChats: 2, canInstall: true }),
    confirmCopy({ available: offer, runningChats: 0, canInstall: false }),
    confirmCopy({ available: offer, runningChats: 2, canInstall: false }),
  ]
  for (const copy of copies) assert.doesNotMatch(JSON.stringify(copy), /—/)
  assert.doesNotMatch(read('./updates.js'), /—/)
  assert.doesNotMatch(read('./InfoBadge.jsx'), /—/)
  assert.doesNotMatch(read('./info-badge.css'), /—/)
})

test('the badge is the info button in the same place, counting only this computer\'s chats', () => {
  const badge = read('./InfoBadge.jsx')
  // A restart stops the chats this computer runs; a chat on another device is
  // not one, and neither is an idle lead the stop plan takes down with its
  // team (it is not running).
  assert.match(badge, /stopTargets\(sessions \?\? \[\], \{ thisDevice \}\)\.runningHere\.length/)
  // The info button keeps its name while there is no update.
  assert.match(badge, /aria-label="About RMA"/)
  // The badge's name starts with its visible label.
  assert.match(badge, /aria-label=\{`\$\{badge\.label\}: RMA \$\{version\}`\}/)
  // The confirmation shares the dialog family and its plumbing.
  assert.match(badge, /className="dv-modal-backdrop"/)
  assert.match(badge, /className="dv-modal"/)
  assert.match(badge, /useDialog\(panelRef, onClose\)/)
  assert.match(badge, /useBack\(true, onClose\)/)
  assert.match(badge, /createPortal\(/)
  assert.match(badge, /pn-btn--danger/)
  assert.match(badge, /copy\.secondary/)
  // The title bar draws it where the info button was.
  assert.match(read('./TitleBar.jsx'), /<InfoBadge onAbout=\{\(\) => setAbout\(true\)\} \/>/)
})

test('the badge CSS reuses the palette, and respects reduced motion both ways', () => {
  const css = read('./info-badge.css')
  // No new colours: the tokens only.
  assert.doesNotMatch(css, /#[0-9a-fA-F]{3,8}\b/, 'no hex colours')
  assert.match(css, /var\(--red\)/)
  assert.match(css, /var\(--accent\)/)
  assert.match(css, /@media \(prefers-reduced-motion: reduce\)/)
  assert.match(css, /html\[data-reduce-motion\] \.ib-badge/)
})

test('only a failed install is called one, not a failed look with an update already known', () => {
  assert.equal(installError({ error: 'offline', failed: null }), null)
  assert.equal(installError({ error: 'bad signature', failed: 'install' }), 'bad signature')
  assert.equal(installError({ error: null, failed: 'install' }), null)
  const src = read('./updates.js')
  assert.match(src, /set\(\{ installing: false, error, failed: 'install' \}\)/)
  assert.match(src, /set\(\{ checking: true, error: null, failed: null \}\)/)
})

test('a card with nothing left to say takes itself away', () => {
  // The Settings switch can answer the question while the card is up.
  assert.match(read('./UpdateCard.jsx'), /if \(!model\) close\(\)/)
})

test('a newer offer takes the older card with it', () => {
  // Each offer is told under its own key, so the old one is settled by that key.
  assert.match(read('./UpdateCard.jsx'), /settle\(`\$\{KEY\}:\$\{raised\.current\}`\)/)
})

test('Later is remembered apart from a card merely shown', () => {
  const { store } = memory()
  postponeUpdate({ store, now: () => 123 })
  assert.equal(updateState().offer, null)
  // With no version found there is nothing to put off.
  assert.equal(store.read().later, undefined)
  assert.match(read('./updates.js'), /const later = \{ version: state\.available\.version, at: now\(\) \}/)
  assert.match(read('./updates.js'), /store\.write\(\{ snoozedVersion: later\.version, snoozedAt: later\.at, later \}\)/)
})
