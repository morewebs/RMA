import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { runInNewContext } from 'node:vm'
import { SKELETON_AFTER_MS, SKELETON_FADE_MS, startupDelayRemaining } from '../src/startup-timing.js'
import { FEATURES } from '../src/features/views.js'
import { SHORTCUTS, moreTools, sidebarShortcuts, splitShortcuts, withLoneTool } from '../src/sidebar-tools.js'
import { readStartupDraft } from '../src/web/startup-draft.js'
import { workspaceBoot } from '../vite.workspace-boot.js'

const read = (name) => readFileSync(new URL(`../${name}`, import.meta.url), 'utf8')

test('a start under 150ms shows no skeleton, and the wait counts from page start', () => {
  assert.equal(SKELETON_AFTER_MS, 150)
  assert.equal(startupDelayRemaining(SKELETON_AFTER_MS, 0), 150)
  assert.equal(startupDelayRemaining(SKELETON_AFTER_MS, 149), 1)
  assert.equal(startupDelayRemaining(SKELETON_AFTER_MS, 2300), 0)
  const css = read('src/workspace-boot.css')
  assert.match(css, new RegExp(`startup-show 120ms linear ${SKELETON_AFTER_MS}ms both`))
  assert.match(css, new RegExp(`startup-leave ${SKELETON_FADE_MS}ms cubic-bezier\\(\\.2, 0, 0, 1\\) both`))
  assert.match(read('src/workspace-boot.html'), /animation\.startTime = 0/)
})

test('every loading placeholder uses the one light, which only moves by transform', () => {
  const css = read('src/skeleton.css')
  const frames = css.slice(css.indexOf('@keyframes skeleton-light'))
  assert.deepEqual([...frames.matchAll(/([a-z-]+): /g)].map(([, name]) => name), ['transform'])
  // Under either switch there is no light to move at all.
  assert.match(css, /@media \(prefers-reduced-motion: no-preference\) \{\s*html:not\(\[data-reduce-motion\]\) :is\(\.skeleton-shape, \.nc-skeleton\)::after/)
  assert.match(read('src/web/ConsoleSkeleton.jsx'), /`skeleton-shape console-skeleton-line/)
  assert.match(read('src/TeamsView.jsx'), /className="skeleton-shape teams-skeleton-bar"/)
  for (const file of ['src/composer.css', 'src/cloud-teams.css', 'src/web/console-skeleton.css']) {
    assert.doesNotMatch(read(file), /@keyframes (nc-shimmer|teams-breathe)/, file)
  }
})

// Runs the head script as a page would, and answers what it left on <html>.
function boot({ store = {}, session = {}, search = '', hash = '', web = false, app = false } = {}) {
  const attributes = {}
  const style = {}
  const root = { dataset: {}, style: { setProperty: (name, value) => { style[name] = value } }, setAttribute: (name, value) => { attributes[name] = value } }
  runInNewContext(read('public/appearance-boot.js'), {
    URLSearchParams, Set, navigator: { userAgent: '' }, window: app ? { __TAURI_INTERNALS__: {} } : {}, location: { search, hash },
    matchMedia: () => ({ matches: false }), localStorage: { getItem: (key) => store[key] ?? null },
    sessionStorage: { getItem: (key) => session[key] ?? null },
    document: { documentElement: root, currentScript: { dataset: web ? { app: 'web' } : {} }, querySelector: () => null, addEventListener() {} },
  })
  return { attributes, style, data: root.dataset, tools: root.dataset.bootTools.split(' ').filter(Boolean) }
}

test('the first frame knows the saved mode, density, motion and sidebar rows', () => {
  const ready = { 'openremote-onboarded': '1' }
  const prefs = (value) => ({ ...ready, 'openremote-prefs': JSON.stringify(value) })
  const local = boot({ store: ready })
  assert.deepEqual({ ...local.data }, { boot: 'desktop', bootTools: 'bots board automations skills' }, 'Issues, Files and Terminal are left for More')
  assert.deepEqual({ ...boot({ store: ready, app: true }).data }, { boot: 'desktop', bootTools: 'bots board automations skills' }, 'the app has the browser there too')
  assert.deepEqual({ ...boot({ store: prefs({ sidebar_tools: ['bots', 'board', 'automations', 'skills', 'files', 'terminal'] }) }).data }, { boot: 'desktop', bootMore: 'none', bootTools: 'bots board automations skills files terminal issues' }, 'one place left over needs no More')
  assert.equal(boot({ store: { ...ready, 'openremote-mode': 'cloud' } }).data.bootMode, 'cloud')
  assert.equal(boot({ web: true }).data.bootMode, 'cloud')
  assert.equal(boot({ store: ready, search: '?mobile' }).data.bootMode, 'cloud', 'a phone is never local')
  assert.equal(boot({ store: prefs({ sidebar_search: 'inline' }) }).data.bootSearch, 'inline')
  assert.ok('data-reduce-motion' in boot({ store: prefs({ reduce_motion: true }) }).attributes)
  assert.ok('data-reduce-motion' in boot({ store: { 'openremote-reduce-motion': '1' } }).attributes)
  assert.equal(boot({ store: prefs({ density: 'compact' }) }).attributes['data-density'], 'compact')
})

test('the startup rows are the sidebar\'s own rows, in its order', () => {
  const lists = [undefined, [], ['board'], ['issues', 'bots', 'board'], ['skills', 'machines', 'bots', 'feed'], ['bots', 'board', 'issues', 'skills', 'automations'], ['machines', 'issues'], ['bots', 'board', 'issues', 'skills', 'browser'], ['board', 'issues', 'skills', 'machines'], ['files', 'bots', 'machines'], ['bots', 'board', 'issues', 'skills', 'files'], ['bots', 'board', 'issues', 'skills', 'files', 'terminal'], ['terminal', 'bots']]
  for (const list of lists) for (const version of [1, 2]) for (const mode of ['local', 'cloud']) for (const app of [false, true]) {
    const where = JSON.stringify({ list, version, mode, app })
    const seen = boot({ app, store: {
      'openremote-onboarded': '1', 'openremote-mode': mode,
      'openremote-prefs': JSON.stringify({ sidebar_tools: list, sidebar_tools_version: version }),
    } })
    const chosen = sidebarShortcuts(list, version).filter((id) => app || id !== 'browser')
    const { fixed, scrolling: own } = splitShortcuts(chosen)
    const { tools: scrolling, more } = withLoneTool(own, moreTools({ shown: chosen, offered: (id) => app || id !== 'browser' }))
    const expected = [...fixed, ...scrolling].filter((id) => mode === 'cloud' || id !== 'machines')
    assert.deepEqual(seen.tools, expected, where)
    assert.equal(seen.data.bootMore !== 'none', more.length > 0, where)
  }
})

test('what the startup screen draws for real is what the app draws', () => {
  const template = read('src/workspace-boot.html')
  const says = (file, pattern) => assert.match(read(file), pattern, file)
  const draws = (text) => assert.ok(template.includes(text), text)
  for (const [id, label, icon] of [['local', 'Local', 'House'], ['cloud', 'Cloud', 'Cloud'], ['teams', 'Teams', 'UsersThree']]) {
    says('src/Sidebar.jsx', new RegExp(`\\['${id}', '${label}', ${icon}\\]`))
    draws(`{{icon ${icon}}}${label}</b>`)
  }
  says('src/Sidebar.jsx', /<Plus size=\{20\} weight="bold" \/>\s*New chat/)
  draws('{{icon Plus bold}}<span>New chat</span>')
  says('src/Sidebar.jsx', /<SlidersHorizontal size=\{16\} weight="bold" \/>/)
  draws('<span>Projects</span>{{icon SlidersHorizontal bold}}{{icon Plus bold}}')
  says('src/SidebarTools.jsx', /<DotsThree size=\{18\} weight="bold"/)
  says('src/SidebarFooter.jsx', /label="Account"/)
  draws('>Account</span>')
  says('src/TitleBar.jsx', /<SidebarSimple weight="duotone"/)
  says('src/TitleBar.jsx', /<Layout size=\{18\}/)
  says('src/InfoBadge.jsx', /<Info size=\{16\} aria-hidden/)
  for (const file of ['src/NewChat.jsx', 'src/web/ConsoleSkeleton.jsx']) says(file, />New chat<|'New chat'\}<\/h1>/)
  draws('>New chat</span>')
  says('src/NewChat.jsx', /: !unresolvedProject \? 'Home folder'/)
  says('src/workspace-boot.css', /\.startup-place::before \{ content: 'Home folder';/)
  says('src/NewChat.jsx', /<DotsThree size=\{18\} weight="bold"/)
  draws('startup-choices">{{icon DotsThree bold}}</span>')
  for (const words of ['This computer', 'Describe the task']) {
    says('src/NewChat.jsx', new RegExp(words))
    draws(words)
  }
  says('src/ChatView.jsx', /'Send a message'/)
  draws('>Send a message</div>')
  // The computer is drawn by hand in all three places.
  const marks = [...template.matchAll(/ d="(M8 11v[^"]+)"/g)].map(([, path]) => path)
  assert.equal(marks.length, 1)
  for (const file of ['src/NewChat.jsx', 'src/web/ConsoleSkeleton.jsx']) {
    for (const path of marks) assert.ok(read(file).includes(path), `${file}: ${path}`)
  }
})

test('bars stand only for what is not known, and nothing else on the screen is one', () => {
  const template = read('src/workspace-boot.html')
  const sidebar = template.slice(template.indexOf('<aside'), template.indexOf('startup-bots"'))
  assert.equal(sidebar.match(/skeleton-shape/g).length, 8)
  const home = template.slice(template.indexOf('startup-home'), template.indexOf('startup-open-chat'))
  // The project and the computer are bars only where they are not known.
  assert.equal(home.match(/skeleton-shape/g).length, 5)
})

test('the line on the box names the project that opens, or shows a bar, and never another name', () => {
  const ready = { 'openremote-onboarded': '1' }
  const last = { ...ready, 'openremote-new-chat-project': JSON.stringify({ id: 'atlas', name: 'At"las' }) }
  const left = (place) => ({ 'openremote-new-chat-places': JSON.stringify({ new: place }) })
  const place = (options) => { const { data, style } = boot(options); return [data.bootPlace, style['--boot-place']] }
  assert.deepEqual(place({ store: last }), [undefined, undefined], 'no project opens in the home folder')
  assert.deepEqual(place({ store: last, session: left({ target: null, projectId: 'atlas' }) }), ['named', '"At\\"las"'])
  assert.deepEqual(place({ store: last, session: left({ target: null, projectId: 'website' }) }), ['unknown', undefined])
  assert.deepEqual(place({ store: { ...last, 'openremote-prefs': '{"privacy_mode":true}' }, session: left({ projectId: 'atlas' }) }), ['unknown', undefined])
  // A draft's own project wins over the place, and the starred setup's comes last.
  const draft = { 'openremote-draft:new': 'words', 'openremote-draft:new#choices': JSON.stringify({ target: null, projectId: 'atlas' }) }
  assert.equal(place({ store: last, session: { ...left({ projectId: 'website' }), ...draft } })[0], 'named')
  const starred = {
    ...last, 'openremote-new-chat-start': JSON.stringify({ mode: 'same', setupId: 's1' }),
    'openremote-presets': JSON.stringify([{ id: 's1', projectId: 'atlas' }]),
  }
  assert.equal(place({ store: starred })[0], 'named')
  // A project on another computer is out of reach in Local.
  assert.equal(place({ store: last, session: left({ target: 'laptop', projectId: 'atlas' }) })[0], undefined)
  assert.equal(place({ store: last, session: left({ target: 'laptop', projectId: 'atlas' }), web: true })[0], 'named')
})

test('the startup message box stands where New chat and a chat have theirs', () => {
  const css = read('src/workspace-boot.css')
  assert.match(css, /\.startup-composer \{\s*flex: none;\s*width: min\(740px, 100% - 72px\);\s*height: 98px;\s*margin-bottom: 32px;/)
  assert.match(css, /\.startup-heading \{\s*position: absolute;\s*inset: 0 0 var\(--startup-foot\);/)
  assert.match(css, /--startup-foot: 168px;/)
  // New chat's headline ends where the message box starts, whose resting height
  // is that foot (the sum in the next test).
  assert.match(read('src/newchat.css'), /\n\.nc-welcome \{\s*flex: 1 1 0;\s*min-height: 0;[^}]*align-items: flex-end;/)
  assert.match(css, /\.startup-workspace \{ --startup-foot: 178px; \}/)
  assert.match(read('src/newchat.css'), /\.is-phone \{ --nc-rest: 178px; \}/)
  assert.match(read('src/chatview.css'), /--cv-gutter: 28px;\s*--cv-measure: 740px;/)
})

test('the slow-start words are measured from the same foot as the headline, never from the message box', () => {
  const css = read('src/workspace-boot.css')
  const [, notice] = css.match(/\n\.startup-notice \{\s*(position: absolute;[^}]*)\}/)
  assert.match(notice, /inset: calc\(50% \+ \(var\(--startup-bar\) - var\(--startup-foot\)\) \/ 2 \+ 32px\) 20px auto/)
  assert.match(notice, /height: 56px;/)
  // The strip, the message box and its margin are that foot.
  const size = (rule, name) => Number(css.match(new RegExp(`\\n\\${rule} \\{[^}]*?${name}: (\\d+)px`))[1])
  assert.equal(size('.startup-context', 'height') + size('.startup-composer', 'height') + size('.startup-composer', 'margin-bottom'), 168)
  // scripts/ui-resilience-smoke.mjs looks at every shape and size.
})

test('a start in Bots draws the list and the conversation it had, and names no bot', () => {
  const start = (view, bots, options = {}) => boot({ ...options, store: {
    'openremote-onboarded': '1', 'openremote-last-view': view,
    ...(bots === undefined ? {} : { 'openremote-bot-names': JSON.stringify({ local: { bots } }) }),
  } }).data
  const many = (count) => Object.fromEntries(Array.from({ length: count }, (_, at) => [`b${at}`, { name: `Secret ${at}` }]))
  assert.equal(start('bots/b1', many(3)).bootBots, 'talk')
  assert.equal(start('bots', many(3)).bootBots, 'land')
  assert.equal(start('bots').bootBots, 'list', 'nothing is known of them yet')
  assert.equal(start('bots', {}).bootBots, 'page', 'no bots opens the page that makes one')
  assert.equal(start('bots/+groups', many(3)).bootBots, 'page')
  assert.equal(start('board', many(3)).bootBots, undefined)
  // The list has its search from six bots, not counting deleted ones.
  assert.match(read('src/BotList.jsx'), /const SEARCH_FROM = 6\r?\n/)
  assert.equal(start('bots', many(6)).bootBotSearch, '')
  assert.equal(start('bots', { ...many(5), gone: { name: 'Gone', deleted: true } }).bootBotSearch, undefined)
  assert.doesNotMatch(JSON.stringify(start('bots/b1', many(6))), /Secret/)
  const template = read('src/workspace-boot.html')
  for (const words of ['<b>Bots</b>', '<span>Search bots</span>', '>Message</span>']) assert.ok(template.includes(words), words)
  assert.match(read('src/BotList.jsx'), /<h1>Bots<\/h1>/)
  assert.match(read('src/BotList.jsx'), /placeholder="Search bots"/)
  assert.match(read('src/BotStart.jsx'), /`Message \$\{name\}`/)
  // It waits, but never long, for the list it already shows the shape of.
  assert.match(read('src/startup-workspace.js'), /unread\(\) && performance\.now\(\) < end/)
  assert.match(read('src/BotList.jsx'), /className="bp-rows"[^>]*aria-busy=\{pending \|\| undefined\}/)
})

test('the message box is drawn only where New chat is what opens', () => {
  const ready = { 'openremote-onboarded': '1' }
  assert.equal(boot({ store: ready, hash: '#new' }).data.bootPane, undefined)
  assert.equal(boot({ store: { ...ready, 'openremote-last-view': 'board' } }).data.bootPane, 'page')
  assert.equal(boot({ store: { ...ready, 'openremote-last-view': 'bots/daily' } }).data.bootPane, 'bots')
  assert.equal(boot({ store: { ...ready, 'openremote-last-view': '0f3a-chat' } }).data.bootPane, 'chat')
  // A view the script does not know would be taken for a chat.
  for (const view of FEATURES.ids) {
    if (!['new', 'settings', 'metrics', 'mobile'].includes(view)) assert.notEqual(boot({ store: ready, hash: `#${view}` }).data.bootPane, 'chat', view)
  }
  assert.equal(boot({ store: ready, search: '?window=chat&chatId=a' }).data.bootPane, 'none')
  assert.equal(boot().data.bootPane, 'none', 'the first run')
})

test('both entry documents use the same complete workspace before React mounts', async () => {
  const template = read('src/workspace-boot.html')
  for (const document of ['index.html', 'web.html']) {
    const html = await workspaceBoot().transformIndexHtml.handler(read(document))
    assert.doesNotMatch(html, /\{\{/, 'an icon or label was left undrawn')
    for (const id of Object.keys(SHORTCUTS)) assert.match(html, new RegExp(`data-tool="${id}"><svg`), id)
    for (const weight of [400, 500, 600]) assert.match(html, new RegExp(`rel="preload" as="font"[^>]+inter-latin-${weight}-normal\\.woff2`))
    assert.match(html, /class="startup-sidebar"/)
    assert.match(html, /<textarea data-startup-draft [^>]+readonly/)
    assert.ok(html.indexOf('data-startup-draft') < html.lastIndexOf('type="module"'))
  }
  assert.doesNotMatch(template, /<form|localStorage|sessionStorage|name="token"/)
})

test('the startup draft snapshot is only captured from an enabled field and can be handed off once', () => {
  const field = { value: 'draft', readOnly: true, dataset: { edited: 'true' }, selectionStart: 1, selectionEnd: 4 }
  const doc = { querySelector: () => field, activeElement: field }
  assert.equal(readStartupDraft(doc), null)
  field.readOnly = false
  const { clear, ...draft } = readStartupDraft(doc)
  assert.deepEqual(draft, { text: 'draft', focused: true, start: 1, end: 4 })
  clear()
  assert.equal(readStartupDraft(doc), null)
  assert.equal(field.value, '')
})
