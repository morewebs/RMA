import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

// Exercise the real Tauri JS API down to its native transport boundary.
let send
let eventHandler
const windowBefore = globalThis.window
try {
  globalThis.window = {
    location: { search: '' },
    // The plugin's switch is told when another window changes it.
    addEventListener() {},
    __TAURI_INTERNALS__: {
      invoke: (...args) => send(...args),
      transformCallback(callback) {
        eventHandler = callback
        return 1
      },
    },
    __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener() { eventHandler = null } },
  }
  const { focusCommands, watchFocus } = await import('./focus-ipc.js')

  test('desktop Focus controls invoke exactly the feature commands with the set payload', async () => {
    const calls = []
    const prefs = { enabled: true, workMinutes: 50, restMinutes: 10 }
    send = (command, payload) => {
      calls.push([command, payload])
      return { ...prefs, revision: 1 }
    }
    for (const action of ['read', 'start', 'pause', 'resume', 'stop']) await focusCommands[action]()
    const reply = await focusCommands.set(prefs)
    const manifest = JSON.parse(readFileSync(new URL('../../../src-tauri/features/focus.json', import.meta.url)))
    assert.equal(manifest.platform, 'desktop')
    assert.deepEqual(calls.map(([command]) => command), manifest.commands)
    assert.deepEqual(calls.at(-1), ['focus_set', prefs])
    assert.deepEqual(reply, { ...prefs, revision: 1 })
  })

  test('Focus watches the main webview and a delayed read cannot replace a newer event', async () => {
    const readAsked = Promise.withResolvers()
    const read = Promise.withResolvers()
    const removed = Promise.withResolvers()
    const seen = []
    const errors = []
    const live = { revision: 4, phase: 'rest', noticeId: 4 }
    send = (command, args) => {
      if (command === 'plugin:event|listen') {
        assert.equal(args.event, 'focus-changed')
        assert.deepEqual(args.target, { kind: 'Webview', label: 'main' })
        return 23
      }
      if (command === 'focus_state') {
        readAsked.resolve()
        return read.promise
      }
      if (command === 'plugin:event|unlisten') {
        assert.equal(args.eventId, 23)
        removed.resolve()
        return undefined
      }
      assert.fail(`Unexpected command ${command}`)
    }
    const dispose = watchFocus((state) => seen.push(state), (err) => errors.push(err))
    await readAsked.promise
    eventHandler({ payload: live })
    read.resolve({ revision: 3, phase: 'work' })
    await new Promise(setImmediate)
    assert.deepEqual(seen, [live])
    assert.deepEqual(errors, [])
    dispose()
    await removed.promise
    assert.equal(eventHandler, null)
  })

  // The tests above run before this cleanup, after their asynchronous invoke calls.
  test.after(() => { globalThis.window = windowBefore })
} catch (err) {
  globalThis.window = windowBefore
  throw err
}
