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
  const settings = await source('./SettingsView.jsx')
  const start = settings.indexOf('id="stg-cloud"')
  const section = settings.slice(start, settings.indexOf('</section>', start))
  assert.match(section, /Privacy &amp; terms<\/h3>\s*<CloudLegalSettings\s*\/>/)
  assert.ok(section.indexOf('data-stg="cloud-account"') < section.indexOf('<CloudLegalSettings'))
  const links = await source('./CloudLegalSettings.jsx')
  assert.match(links, /https:\/\/rma\.moreweb\.space/)
  for (const path of ['privacy', 'terms', 'delete-account']) assert.ok(links.includes(`'/${path}'`))
  assert.match(links, /openExternal\(url\)/)
})
