import assert from 'node:assert/strict'
import test from 'node:test'
import { BOT_FACES, botFace, faceAvatar, isFaceAvatar } from './bot-faces.js'
import { STARTER_TEMPLATES, createBotFromTemplate } from './bots.js'

test('each saved face is recovered independently of the bot name, slug or template', () => {
  const old = 'morning-repo-digest'
  const renamed = 'weekly-release-notes'
  for (const face of BOT_FACES) {
    const stored = faceAvatar(face.id)
    assert.ok(isFaceAvatar(stored))
    assert.equal(botFace(old, stored), face)
    assert.equal(botFace(renamed, stored), face)
  }
})

test('starter faces distinguish the featured jobs and recognize legacy template copies', () => {
  const starters = STARTER_TEMPLATES.slice(0, 3)
  assert.equal(new Set(starters.map(({ id }) => botFace(id).id)).size, starters.length)
  for (const template of STARTER_TEMPLATES) {
    const { config } = createBotFromTemplate(template, { existingIds: [template.id] })
    assert.equal(botFace(config.id, config.avatar), botFace(template.id))
  }
})

test('legacy initials and unknown face codes resolve to a steady decorative face', () => {
  assert.equal(isFaceAvatar('RR'), false)
  assert.equal(isFaceAvatar('@99'), false)
  assert.equal(botFace('release-review', 'RR'), botFace('release-review'))
  assert.equal(botFace('release-review', '@99'), botFace('release-review'))
})
