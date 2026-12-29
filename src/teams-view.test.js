import assert from 'node:assert/strict'
import { after, before, test } from 'node:test'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { createServer } from 'vite'
import { featureViews } from '../vite.features.js'

const directory = {
  state: null, teams: [], invites: [], joinable: [], request: async () => ({}),
  reload() {}, selected: null, selectTeam() {}, news: [], sawShared() {},
}
const invites = ['Design', 'Platform'].map((name, i) => ({ id: 'i' + i, team_id: 't' + i, team_name: name, role: 'member', member_count: 3 }))

let vite, TeamsView, Offers, ConsoleContext, TeamsContext
before(async () => {
  vite = await createServer({ configFile: false, plugins: [featureViews()], server: { middlewareMode: true, hmr: false, watch: null },
    optimizeDeps: { noDiscovery: true }, oxc: { jsx: { runtime: 'automatic' } } })
  ;({ default: TeamsView, Offers } = await vite.ssrLoadModule('/src/TeamsView.jsx'))
  ;({ ConsoleContext } = await vite.ssrLoadModule('/src/state/console.jsx'))
  ;({ TeamsContext } = await vite.ssrLoadModule('/src/use-team.js'))
})
after(() => vite?.close())

function signedOut(cloud, props = { signedIn: false }, sessions = []) {
  const value = {
    cloud, connection: { state: 'connected' }, sessions, devices: [],
    signInCloud: async () => ({ opened: true }), cancelCloudSignIn: async () => {},
  }
  return renderToStaticMarkup(createElement(ConsoleContext.Provider, { value },
    createElement(TeamsContext.Provider, { value: { teams: directory.teams } }, createElement(TeamsView, { directory, ...props }))))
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

test('a connected computer whose account sign-in ended gets a sign-in button, not Retry', () => {
  const ended = { ...directory, state: { error: 'Sign in to RMA Cloud to use Teams.', signInEnded: true } }
  const show = (cloud) => signedOut({ state: 'online', ...cloud }, { directory: ended, signedIn: true, signInEnded: true })
  const html = show({ sign_in_pending: false })
  assert.match(html, /<button[^>]*>Sign in again<\/button>/)
  assert.doesNotMatch(html, />Retry<|New team|Join with a code|Create team/)
  const waiting = show({ sign_in_pending: true })
  assert.match(waiting, />Open browser</)
  assert.match(waiting, />Cancel</)
})

const signedIn = (extra, sessions) => signedOut({ state: 'online' }, { directory: { ...directory, state: {}, ...extra }, signedIn: true }, sessions)

test('someone on no team names one straight away, or joins with a code', () => {
  const html = signedIn()
  assert.match(html, /Name your team/)
  assert.match(html, />Create team</)
  assert.match(html, />Join with a code</)
})

test('an account without Teams joins a team, and starts none', () => {
  const html = signedIn({ canCreate: false })
  assert.match(html, /Teams is not included with this account\./)
  assert.match(html, />Join team</)
  assert.doesNotMatch(html, /Name your team|Create team|Start a team/)
})

test('a locked team says why', () => {
  const team = { id: 'a', name: 'Atlas', role: 'owner', member_count: 3 }
  assert.match(signedIn({ teams: [team], selected: { ...team, locked: true } }), /This team is locked because/)
  assert.doesNotMatch(signedIn({ teams: [team], selected: team }), /This team is locked/)
})

test('the team is the page: its name is the heading and opens the other teams', () => {
  const team = { id: 'a', name: 'Atlas', role: 'owner', member_count: 3 }
  const html = signedIn({ teams: [team], selected: team })
  assert.match(html, /<h1[^>]*><button[^>]*aria-haspopup="listbox"[^>]*><span class="pv">Atlas<\/span>/)
  assert.doesNotMatch(html, /<h1[^>]*>Teams</)
  assert.match(html, /People<span class="teams-count">3<\/span>/)
})

test('what the team shares comes first, and only a team of one opens on its people', () => {
  const chat = { id: 'c', harness: 'claude', title: 'Mine', updated_at: 1 }
  const tabs = (team, sessions = [chat]) => signedIn({ teams: [team], selected: team }, sessions)
  const team = { id: 'a', name: 'Atlas', role: 'owner', member_count: 3 }
  assert.match(tabs(team), /aria-selected="true"[^>]*>Chats/)
  assert.match(tabs({ ...team, member_count: 1 }), /aria-selected="true"[^>]*>People/)
  assert.match(tabs(team), />Share a chat</)
  // With no chat of your own there is nothing to share yet.
  assert.doesNotMatch(tabs(team, []), />Share a chat</)
  assert.doesNotMatch(tabs({ ...team, role: 'viewer' }), />Share a chat</)
})

test('only an account whose email is unproven is asked to verify it', () => {
  assert.match(signedIn({ unverified: true, email: 'a@x.dev' }), /Verify <span class="pv">a@x\.dev<\/span> to send invitations/)
  assert.doesNotMatch(signedIn(), /Verify/)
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
