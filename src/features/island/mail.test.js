import assert from 'node:assert/strict'
import { test } from 'node:test'
import { mailError, mailMessage } from './mail.js'

test('a message needs a recipient', () => {
  assert.equal(mailMessage({ to: '  ', subject: 'x' }, 'a.pdf').error, 'Add a recipient.')
})

test('an empty subject is the file name, else File', () => {
  const made = mailMessage({ to: ' a@b.test ', subject: 'Report', body: 'hi' }, 'a.pdf')
  assert.deepEqual(made, { to: 'a@b.test', subject: 'Report', body: 'hi' })
  assert.equal(mailMessage({ to: 'a@b.test', subject: ' ' }, 'a.pdf').subject, 'a.pdf')
  assert.deepEqual(mailMessage({ to: 'a@b.test' }, ''), { to: 'a@b.test', subject: 'File', body: '' })
})

test('the shell codes have their own words', () => {
  assert.equal(mailError('no-mail-app'), 'No mail app is set up on this computer.')
  assert.equal(mailError('gone'), 'That copy is no longer there. Drop the file again.')
})
