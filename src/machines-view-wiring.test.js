// The Machines list sorts whatever the daemon sent. A device row without a
// name used to take `localeCompare` down with a TypeError, and the boundary
// then showed the whole view as an error card.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'

const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')
const view = read('./MachinesView.jsx')

test('the machines list takes its rows and names through shape.js', () => {
  assert.match(view, /import \{ list as asList, text \} from '\.\/shape\.js'/)
  assert.match(view, /const rows = asList\(devices\)/)
  assert.match(view, /splitDevices\(/)
  assert.doesNotMatch(view, /\.name\.localeCompare|\[\.\.\.\(devices \?\? \[\]\)\]/)
})

test('the web console shows the same list in its settings', () => {
  assert.match(read('./web/WorkspaceSettings.jsx'), /<MachinesView embedded web /)
})

test('nothing of the SSH config is read before the button for it is pressed', () => {
  const modal = read('./AddMachineModal.jsx')
  assert.equal(modal.match(/setup\.hosts\(\)/g).length, 1)
  assert.match(modal, /const showHosts = async \(\) => \{[\s\S]*?setup\.hosts\(\)/)
  assert.equal(modal.match(/showHosts/g).length, 2, 'its one definition and its one button')
  assert.match(modal, /onClick=\{showHosts\}>Show my SSH hosts</)
  assert.doesNotMatch(view, /setup\.hosts/)
})
