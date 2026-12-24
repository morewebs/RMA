import assert from 'node:assert/strict'
import { after, before, test } from 'node:test'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { createServer } from 'vite'

const directory = {
  state: null, teams: [], invites: [], joinable: [], request: async () => ({}),
  reload() {}, selected: null, selectTeam() {},
}
const invites = ['Design', 'Platform'].map((name, i) => ({ id: 'i' + i, team_id: 't' + i, team_name: name, role: 'member', member_count: 3 }))

let vite, TeamsView, Offers, ConsoleContext
before(async () => {
  vite = await createServer({ configFile: false, server: { middlewareMode: true, hmr: false, watch: null },
    optimizeDeps: { noDiscovery: true }, oxc: { jsx: { runtime: 'automatic' } } })
  ;({ default: TeamsView, Offers } = await vite.ssrLoadModule('/src/TeamsView.jsx'))
  ;({ ConsoleContext } = await vite.ssrLoadModule('/src/state/console.jsx'))
})
after(() => vite?.close())

function signedOut(cloud) {
  const value = {
    cloud, connection: { state: 'connected' },
    signInCloud: async () => ({ opened: true }), cancelCloudSignIn: async () => {},
  }
  return renderToStaticMarkup(createElement(ConsoleContext.Provider, { value },
    createElement(TeamsView, { directory, signedIn: false })))
}

test('signed out, Teams starts the Cloud sign-in itself instead of sending the person to Account', () => {
  const html = signedOut({ state: 'signed_out' })
  assert.match(html, /<button[^>]*>Sign in<\/button>/)
  assert.doesNotMatch(html, /Open Account/)
})

test('while the browser sign-in is open, Teams offers to open the page, copy its link or cancel', () => {
  const html = signedOut({ state: 'signing_in' })
  assert.match(html, />Open browser</)
  assert.match(html, />Copy link</)
  assert.match(html, />Cancel</)
  assert.doesNotMatch(html, /<button[^>]*>Sign in<\/button>/)
})

const offers = (props) => renderToStaticMarkup(createElement(Offers, {
  invites, joinable: [], request: async () => ({}), onJoined() {}, ...props,
}))

test('at a full height, waiting invitations are listed under their heading', () => {
  const html = offers({ short: false })
  assert.match(html, /Design/)
  assert.doesNotMatch(html, /aria-expanded/)
})

test('in a short window, waiting invitations fold into a heading line the person can open', () => {
  const html = offers({ short: true })
  assert.match(html, /<h2[^>]*><button[^>]*aria-expanded="false"[^>]*>Waiting for you<span class="teams-count">2<\/span>/)
  assert.doesNotMatch(html, /Design/)
})
