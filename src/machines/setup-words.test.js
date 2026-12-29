import assert from 'node:assert/strict'
import test from 'node:test'
import { readAddress, runLine } from './setup-words.js'

test('an address is taken the way people paste it', () => {
  assert.equal(readAddress(' ssh root@10.0.0.4 '), 'root@10.0.0.4')
  assert.equal(readAddress('build-arm'), 'build-arm')
  assert.equal(readAddress('me@[fe80::1]'), 'me@[fe80::1]')
})

test('nothing that SSH or a shell would read as more than a host', () => {
  for (const value of ['', '-oProxyCommand=x', 'ssh -p 22 host', 'host;ls', 'a b', '$(x)', "h'"]) assert.equal(readAddress(value), null, value)
})

test('a failure offers the way out that can work', () => {
  const failed = (problem) => runLine({ state: 'failed', problem })
  assert.deepEqual([failed('password').paste, failed('password').retry], [true, true])
  assert.deepEqual([failed('key_changed').paste, failed('key_changed').retry], [false, false])
  assert.equal(failed('unsupported').retry, false)
  assert.equal(runLine({ state: 'failed', problem: 'newer', message: 'The disk is full' }).text, 'The disk is full')
  assert.equal(runLine({ state: 'apps', app: 'Codex' }).text, 'Installing Codex')
})
