import assert from 'node:assert/strict'
import test from 'node:test'
import { botLabel, botsOn, chatLabel, forgetBotNames, machineOf, rememberBots, setOwnDevice } from './bot-names.js'

const bot = (id, name) => ({ config: { id, name, avatar: '@01' } })

test('a bot chat is called by its bot, and an unknown bot leaves the title alone', () => {
  forgetBotNames()
  const chat = { id: 'c', title: 'Look at the release', bot_id: 'scout' }
  assert.equal(chatLabel(chat), 'Look at the release')
  rememberBots(null, { bots: [bot('scout', 'Scout')] })
  assert.equal(chatLabel(chat, { title: 'Newer title' }), 'Scout')
  assert.equal(chatLabel({ id: 'd', title: 'Mine' }), 'Mine')
  assert.equal(botLabel({ id: 'd', title: 'Mine' }), null)
})

test('a run says what it was, and a group chat carries the name of the group', () => {
  forgetBotNames()
  rememberBots(null, {
    bots: [bot('scout', 'Scout'), bot('relay', 'Relay')],
    groups: [{ id: 'crew', name: 'Release crew', bot_ids: ['scout', 'relay'] }],
  })
  assert.equal(botLabel({ bot_id: 'scout', started_by: 'webhook', title: 'Webhook: ci' }), 'Scout · Webhook: ci')
  assert.equal(botLabel({ bot_id: 'scout', brief_mode: 'look_around', title: 'Scout (look_around)' }), 'Scout · Routine')
  assert.equal(botLabel({ bot_id: 'scout', participant_bot_ids: ['relay', 'scout'] }), 'Release crew')
})

test('bots are kept per machine, and one that is gone keeps its name', () => {
  forgetBotNames()
  setOwnDevice('laptop')
  rememberBots('laptop', { bots: [bot('scout', 'Scout')] })
  rememberBots('desk', { bots: [bot('scout', 'Desk scout')] })
  assert.equal(machineOf({ executor: 'laptop' }), machineOf({}))
  assert.equal(botLabel({ bot_id: 'scout', executor: 'laptop' }), 'Scout')
  assert.equal(botLabel({ bot_id: 'scout', executor: 'desk' }), 'Desk scout')
  rememberBots('laptop', { bots: [] })
  assert.equal(botsOn('laptop').bots.scout.deleted, true)
  assert.equal(botLabel({ bot_id: 'scout' }), 'Scout (deleted)')
})

test('an open question is counted for the tile', () => {
  forgetBotNames()
  rememberBots(null, { bots: [{ ...bot('scout', 'Scout'), questions: [{ id: 'q', question: 'Ship it?', status: 'open' }] }] })
  assert.equal(botsOn(null).bots.scout.asks, 1)
})
