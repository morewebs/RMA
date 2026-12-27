import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { DaemonApi } from './api/daemon.js'

const source = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')

test('machine details does not render chat history or open individual chats', () => {
  const machine = source('./MachineModal.jsx')
  assert.doesNotMatch(machine, /Chats it runs|sessionRows\.map|onOpenChat/)
})

test('machine details opens the shared Apps manager on that machine', () => {
  const machine = source('./MachineModal.jsx')
  assert.match(machine, /<HarnessManagerModal\s+initialDeviceId=\{isMe \? null : device\.id\}/)
  assert.doesNotMatch(machine, /installHarness\(/)
})

test('the installer command stays behind a disclosure in Apps', () => {
  const apps = source('./HarnessManagerModal.jsx')
  assert.match(apps, /<details className="dv-install-more">[\s\S]*?Show the command[\s\S]*?\{row\.installCommand\}[\s\S]*?<\/details>/)
  assert.match(apps, /await installHarness\(machineId, harnessId, \{ \.\.\.options, deviceId \}\)/)
})

test('a change the account refuses for want of a sign-in says so', async () => {
  const api = new DaemonApi('http://127.0.0.1:1', 'token')
  const refuse = (message) => { api.call = async () => { throw Object.assign(new Error(message), { status: 401 }) } }
  for (const change of [() => api.removeDevice('d1'), () => api.setDeviceKind('d1', 'machine'), () => api.createEnrollment()]) {
    refuse('sign in to RMA Cloud again to change your devices')
    await assert.rejects(change, { code: 'cloud_sign_in_required' })
    refuse('HTTP 401')
    await assert.rejects(change, (error) => error.code === undefined, 'the daemon refusing its own token is something else')
  }
})

test('machine details offers the sign-in a change needs, in place of the change', () => {
  const machine = source('./MachineModal.jsx')
  assert.match(machine, /err\?\.code === 'cloud_sign_in_required'\) setRefusedAt\(\{ count: signInCount \}\)/)
  assert.match(machine, /onClick=\{signIn\.start\}[^>]*>Sign in again</)
  assert.match(machine, /confirmRemove && !needsSignIn/)
})
