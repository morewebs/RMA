import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const text = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')
const hook = text('./use-pairing.js')
const section = text('./PairingSection.jsx')
const card = text('./PairingCard.jsx')
const roster = text('./PairedPhonesList.jsx')
const mobile = text('./MobileView.jsx')
const pairingBundle = [hook, section, card, roster].join('\n')

test('visiting Mobile reads guests and only clicking the blurred QR mints an invite', () => {
  assert.match(hook, /await api\.phones\(\)/)
  assert.match(section, /onStart=\{\(\) => change\('start'\)\}/)
  assert.match(card, /disabled=\{!!busy\}[\s\S]{0,60}onClick=\{onStart\}/)
  assert.doesNotMatch(pairingBundle, /\bapi\.start\(|useEffect\(\(\) => change\('start'\)/)
  assert.match(card, /<GuestQrCode url=\{live\.url\}/)
  assert.match(section, /onCancel=\{\(\) => change\('cancel'\)\}/)
})

test('only a successful guest list can show the empty state', () => {
  assert.match(
    roster,
    /!guests \? \([\s\S]*?<LoadingIndicator[\s\S]*?guests\.length === 0 \? \([\s\S]*?No paired phones yet/,
  )
  assert.match(hook, /if \(!disposed\) setListError\(pairingError\(err\)\)/)
})

test('revoking a paired phone uses the removal lock and puts the safe Keep action first', () => {
  assert.match(hook, /createRemovalLock\(\)/)
  assert.match(hook, /if \(action === 'revoke' && !revokeLock\.current\.claim\(id\)\) return/)
  const keepAt = roster.search(/>\s*Keep\s*</)
  const removeAt = roster.search(/>\s*Remove access\s*</)
  assert.ok(keepAt > 0 && keepAt < removeAt, 'Keep comes before Remove access in the armed row')
  assert.match(roster, /event\.key === 'Escape'/)
})

test('account-free guest pairing is separate from Cloud and never starts on Android', () => {
  assert.match(mobile, /\{!isMobile && <PairingSection \/>\}/)
  assert.match(mobile, /id="cloud-phones-heading">Cloud phones/)
  assert.match(card, /any network without signing in/)
  assert.doesNotMatch(pairingBundle, /Same network only|not encrypted|CloudStateRow/i)
})

test('paired phones header stays silent when healthy and avoids relay jargon', () => {
  assert.doesNotMatch(roster, /Relay connected|Relay disconnected/i)
  assert.doesNotMatch(card, /Reconnecting to the relay/i)
  assert.match(roster, /hasSnapshot && !relayOnline && !pairingActive/)
})
