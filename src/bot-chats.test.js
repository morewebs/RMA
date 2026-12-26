import assert from 'node:assert/strict'
import test from 'node:test'
import {
  botRoute, botScreen, botStatus, botsView, conversationKey, conversationsOf, currentConversation, groupIdOf, groupKey,
  isBackgroundRun, isBotsView, landingBot, lastLine, movedOrder, neighbourBot, normalizePlaces, onMachine,
  orderBots, ownerBot, parseBotsView, placesOf, routeHistory, runTitle, runWord, screenView, sessionsById, withPlace,
} from './bot-chats.js'

const chat = (id, extra = {}) => ({ id, bot_id: 'scout', status: 'idle', updated_at: 1, ...extra })
const bot = (id, created_at, extra = {}) => ({ config: { id, created_at }, ...extra })

test('a bot, its chat and a group each have an address that reads back', () => {
  assert.equal(botsView(), 'bots')
  assert.equal(botsView('scout'), 'bots/scout')
  assert.equal(botsView('scout', 'c1'), 'bots/scout/c1')
  assert.deepEqual(parseBotsView('bots'), { bot: null, chat: null })
  assert.deepEqual(parseBotsView('bots/scout/c1'), { bot: 'scout', chat: 'c1' })
  const group = botsView(groupKey('crew'), 'c2')
  assert.equal(group, 'bots/group:crew/c2')
  assert.equal(groupIdOf(parseBotsView(group).bot), 'crew')
  assert.equal(parseBotsView('botsy'), null)
  assert.equal(isBotsView('new'), false)
  assert.deepEqual(parseBotsView('bots/%'), { bot: '%', chat: null })
})

test('the pages of Bots never take the address of a bot', () => {
  assert.equal(botScreen(screenView('new')), 'new')
  assert.equal(botScreen(botsView('new')), null)
  assert.equal(botScreen('bots'), null)
  assert.equal(parseBotsView(screenView('groups')).chat, null)
})

test('a history that holds a bot chat is rewritten in place, without a Back step that stands still', () => {
  const byId = sessionsById([chat('talk'), { id: 'plain' }])
  const plain = { history: ['new', 'plain'], hIndex: 1 }
  assert.equal(routeHistory(plain, byId), plain)
  assert.deepEqual(routeHistory({ history: ['new', 'talk', 'plain'], hIndex: 1 }, byId),
    { history: ['new', 'bots/scout/talk', 'plain'], hIndex: 1 })
  assert.deepEqual(routeHistory({ history: ['new', 'bots/scout/talk', 'talk', 'plain'], hIndex: 3 }, byId),
    { history: ['new', 'bots/scout/talk', 'plain'], hIndex: 2 })
})

test('an old link to a bot chat, or to a worker it started, leads into Bots', () => {
  const byId = sessionsById([
    chat('talk'),
    { id: 'worker', parent: { chat: 'talk' } },
    { id: 'helper', parent: { chat: 'worker' } },
    { id: 'plain' },
    { id: 'loop-a', parent: { chat: 'loop-b' } }, { id: 'loop-b', parent: { chat: 'loop-a' } },
  ])
  assert.equal(botRoute('talk', byId), 'bots/scout/talk')
  assert.equal(botRoute('helper', byId), 'bots/scout/helper')
  assert.equal(botRoute('plain', byId), null)
  assert.equal(botRoute('gone', byId), null)
  assert.equal(ownerBot(byId.get('loop-a'), byId), null)
})

test('a group chat belongs to the group with exactly its bots, else to the bot that led it', () => {
  const session = chat('g', { participant_bot_ids: ['scout', 'writer'] })
  const groups = [{ id: 'crew', bot_ids: ['writer', 'scout'] }, { id: 'all', bot_ids: ['writer', 'scout', 'x'] }]
  assert.equal(conversationKey(session, groups), 'group:crew')
  assert.equal(conversationKey(session, []), 'scout')
  assert.equal(conversationKey(chat('one', { participant_bot_ids: ['scout'] }), groups), 'scout')
})

test('a run nobody was there for is known by its origin, its brief or its old title', () => {
  assert.equal(isBackgroundRun(chat('a', { started_by: 'routine', brief_mode: 'interactive' })), true)
  assert.equal(isBackgroundRun(chat('b', { brief_mode: 'look_around' })), true)
  assert.equal(isBackgroundRun(chat('c', { title: 'Handoff from @writer: Check it' })), true)
  assert.equal(isBackgroundRun(chat('d', { title: 'Webhook: deploy' })), true)
  assert.equal(isBackgroundRun(chat('e', { title: 'Morning brief (interactive)' })), true)
  assert.equal(isBackgroundRun(chat('f', { title: 'What is a webhook?', brief_mode: 'interactive' })), false)
  assert.equal(runWord(chat('g', { started_by: 'handoff' })), 'Handoff')
  assert.equal(runTitle(chat('h', { title: 'Morning brief (interactive)' })), 'Morning brief')
})

test('the current conversation is the kept one, else the newest a person had with this bot alone', () => {
  const sessions = [
    chat('old', { updated_at: 10 }),
    chat('new', { updated_at: 20 }),
    chat('run', { updated_at: 90, started_by: 'routine' }),
    chat('worker', { updated_at: 80, parent: { chat: 'new' } }),
    chat('crowd', { updated_at: 70, participant_bot_ids: ['scout', 'writer'] }),
    chat('filed', { updated_at: 60 }),
    chat('other', { updated_at: 95, bot_id: 'writer' }),
  ]
  const own = conversationsOf('scout', { sessions, archived: new Set(['filed']) })
  assert.deepEqual(own.talks.map(({ id }) => id), ['crowd', 'new', 'old'])
  assert.deepEqual(own.runs.map(({ id }) => id), ['run'])
  assert.equal(currentConversation('scout', own).id, 'new')
  assert.equal(currentConversation('scout', own, { chat: 'old' }).id, 'old')
  // A run can never be what a bot opens on, even if one was kept by mistake.
  assert.equal(currentConversation('scout', own, { chat: 'run' }).id, 'new')
  assert.equal(currentConversation('scout', own, { chat: 'deleted' }).id, 'new')
  assert.equal(currentConversation('scout', own, { fresh: true }), null)
})

test('what was sent last decides which conversation is newest, not what moved last', () => {
  const sessions = [chat('a', { updated_at: 90, last_prompt_at: 5 }), chat('b', { updated_at: 50, last_prompt_at: 40 })]
  assert.deepEqual(conversationsOf('scout', { sessions }).talks.map(({ id }) => id), ['b', 'a'])
})

test('a bot lists the chats of the machine it lives on', () => {
  assert.equal(onMachine({ id: 'a' }, null, 'here'), true)
  assert.equal(onMachine({ id: 'a', executor: 'here' }, null, 'here'), true)
  assert.equal(onMachine({ id: 'a', executor: 'there' }, null, 'here'), false)
  assert.equal(onMachine({ id: 'a', executor: 'there' }, null, null), true)
  assert.equal(onMachine({ id: 'a', executor: 'there' }, 'there', 'here'), true)
  assert.equal(onMachine({ id: 'a' }, 'there', 'here'), false)
})

test('a row carries its most important status', () => {
  const rows = [
    { id: 'a', polledStatus: 'working', updatedAt: 9 },
    { id: 'b', polledStatus: 'idle', updatedAt: 9 },
  ]
  const seen = { a: 1, b: 1 }
  assert.equal(botStatus({ rows: [...rows, { id: 'c', attention: { id: 'd' } }], seen, paused: true }), 'needs')
  assert.equal(botStatus({ questions: 1 }), 'needs')
  assert.equal(botStatus({ rows, seen, paused: true }), 'working')
  assert.equal(botStatus({ rows: [rows[1]], seen, paused: true }), 'unread')
  assert.equal(botStatus({ rows: [rows[1]], seen: { b: 9 }, paused: true }), 'paused')
  assert.equal(botStatus(), null)
})

test('bots stand pinned, then as dragged, then as made, whatever they are doing', () => {
  const bots = [bot('c', 3), bot('a', 1), bot('b', 2), bot('d', 4, { preferences: { pinned: true } }), bot('x', 0, { config: { id: 'x', deleted_at: 5 } })]
  const ids = (options) => orderBots(bots, options).map(({ config }) => config.id)
  assert.deepEqual(ids(), ['d', 'a', 'b', 'c'])
  assert.deepEqual(ids({ pinned: ['c'] }), ['c', 'd', 'a', 'b'])
  assert.deepEqual(ids({ order: ['b', 'a'] }), ['d', 'b', 'a', 'c'])
  assert.deepEqual(movedOrder(['a', 'b', 'c'], 'a', 'c'), ['b', 'c', 'a'])
  assert.deepEqual(movedOrder(['a', 'b', 'c'], 'c', 'a'), ['c', 'a', 'b'])
  assert.equal(movedOrder(['a', 'b'], 'a', 'a'), null)
})

test('next and previous walk the bots around the ends', () => {
  assert.equal(neighbourBot(['a', 'b'], 'b', 1), 'a')
  assert.equal(neighbourBot(['a', 'b'], 'a', -1), 'b')
  assert.equal(neighbourBot(['a', 'b'], null, 1), 'a')
  assert.equal(neighbourBot([], 'a', 1), null)
  assert.equal(landingBot(['a', 'b'], 'b'), 'b')
  assert.equal(landingBot(['a', 'b'], 'gone'), 'a')
  assert.equal(landingBot([], 'gone'), null)
})

test('a row shows the last thing said, in one line', () => {
  assert.equal(lastLine([
    { kind: 'message', role: 'user', text: 'Hello' },
    { kind: 'message', role: 'assistant', text: '## Done\n\nSee [the notes](x) and `a.js`.' },
    { kind: 'tool' }, { kind: 'message', role: 'note', text: 'Stopped' },
  ]), 'Done See the notes and a.js.')
  assert.equal(lastLine([{ type: 'message.added', message: { role: 'user', text: 'Go' } }]), 'You: Go')
  assert.equal(lastLine([{ kind: 'message', role: 'user', text: 'Go' }, { kind: 'message', role: 'agent', text: 'Gone' }]), 'Gone')
  assert.equal(lastLine([]), '')
})

test('what this console keeps is repaired on the way in and changed per machine', () => {
  const places = normalizePlaces({
    local: { last: 'scout', order: ['a', 3], chats: { scout: { chat: 'c1' }, writer: { fresh: 1 }, bad: { chat: 4 } } },
    broken: null,
  })
  assert.deepEqual(placesOf(places, null), { last: 'scout', order: ['a'], chats: { scout: { chat: 'c1' }, writer: { fresh: true } } })
  const next = withPlace(places, 'mac', { last: 'x', chats: { x: { chat: 'c9' } } })
  assert.deepEqual(placesOf(next, 'mac').chats, { x: { chat: 'c9' } })
  assert.deepEqual(placesOf(next, null), placesOf(places, null))
  assert.deepEqual(normalizePlaces('nonsense'), {})
})
