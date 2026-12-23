import assert from 'node:assert/strict'
import test from 'node:test'
import { globalActions, inAppGlobalConflicts } from './shortcuts.js'

test('global actions have a separate scope and none has a default key', () => {
  const fixture = { id: 'fixture-action', scope: 'global', keys: null }
  assert.deepEqual(globalActions().map((a) => [a.id, a.keys]), [['island-toggle', null], ['island-new', null]])
  assert.deepEqual(globalActions([{ id: 'local' }, fixture]), [fixture])
})

test('global conflict checks use live App and browser bindings, not shadowed defaults', () => {
  const rows = inAppGlobalConflicts({ palette: 'Mod+Shift+Y', 'browser-zoom-in': null }, false)
  assert.ok(rows.includes('Control+Shift+Y'))
  assert.ok(rows.includes('Control+-'))
  assert.ok(!rows.includes('Control+K'))
  assert.ok(!rows.includes('Control+='))
})

test('global conflicts distinguish macOS Command from literal Control', () => {
  const rows = inAppGlobalConflicts({ palette: 'Ctrl+Alt+Y' }, true)
  assert.ok(rows.includes('Control+Alt+Y'))
  assert.ok(rows.includes('Super+N'))
  assert.ok(!rows.includes('Control+N'))
})

test('the browser bundle neither invokes commands nor subscribes to native keys', async () => {
  const {
    globalKeysHandlers, globalKeysReport, onGlobalKey,
  } = await import('./global-keys.js')
  assert.equal(await globalKeysHandlers(['fixture'], {}, false), null)
  assert.equal(await globalKeysReport(), null)
  const unlisten = await onGlobalKey(() => assert.fail('unexpected native event'))
  assert.doesNotThrow(unlisten)
})
