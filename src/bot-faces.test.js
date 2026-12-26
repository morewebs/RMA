import assert from 'node:assert/strict'
import test from 'node:test'
import { BOT_FACES, FACE_COLOURS, botFace, faceAvatar, faceColour, isFaceAvatar } from './bot-faces.js'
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

test('a face can wear another colour, and its own colour keeps the short form', () => {
  assert.equal(new Set(FACE_COLOURS.map(({ color }) => color)).size, FACE_COLOURS.length)
  assert.equal(faceAvatar('01', '01'), '@01')
  const stored = faceAvatar('01', '05')
  assert.equal(stored, '@01:05')
  assert.ok(isFaceAvatar(stored))
  const face = botFace('any-bot', stored)
  assert.equal(face.shape, BOT_FACES[0].shape)
  assert.equal(face.color, FACE_COLOURS.find(({ id }) => id === '05').color)
  assert.equal(faceColour(face), '05')
  assert.equal(faceColour(BOT_FACES[2]), '03')
  assert.equal(botFace('other-bot', stored), face, 'the same object each time')
  assert.equal(isFaceAvatar('@01:99'), false)
})

test('no two faces share an outline', () => {
  assert.equal(new Set(BOT_FACES.map(({ shape }) => shape)).size, BOT_FACES.length)
  // Two outlines of straight lines alone, with as many corners, look the same at 24px.
  const plain = BOT_FACES.filter(({ shape }) => !/[ACQST]/i.test(shape)).map(({ shape }) => shape.match(/-?[\d.]+/g).length)
  assert.equal(new Set(plain).size, plain.length)
})
