import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import test from 'node:test'
import { searchSettings } from './settings-search.js'

const source = (name) => readFile(new URL(name, import.meta.url), 'utf8')

test('account deletion and legal pages are indexed on the phone', () => {
  for (const [phrase, id] of [
    ['delete account', 'cloud-account-deletion'],
    ['privacy policy', 'cloud-privacy'],
    ['terms of service', 'cloud-terms'],
  ]) {
    assert.ok(searchSettings(phrase).some(({ key, section }) => key === id && section === 'cloud'), id)
  }
})

test('Cloud Settings includes the legal rows separately from sign-out', async () => {
  const section = await source('./settings-pages/Account.jsx')
  assert.match(section, /title="Privacy & terms">\s*<CloudLegalSettings\s*\/>/)
  assert.ok(section.indexOf('<CloudStateRow') > 0 && section.indexOf('<CloudStateRow') < section.indexOf('<CloudLegalSettings'))
  assert.match(await source('./CloudStateRow.jsx'), /data-stg=\{identity \? 'cloud-account' : undefined\}/)
  const links = await source('./CloudLegalSettings.jsx')
  assert.match(links, /https:\/\/rma\.moreweb\.space/)
  for (const path of ['privacy', 'terms', 'delete-account']) assert.ok(links.includes(`'/${path}'`))
  assert.match(links, /openExternal\(url\)/)
})
