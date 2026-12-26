// Add a machine and the web console's first page explain the same two ways a
// computer joins, from one component.

import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')

test('Windows and Mac steps stand beside the Linux command in both places', () => {
  const paths = read('./MachinePaths.jsx')
  assert.match(paths, /<h3>Windows or Mac<\/h3>/)
  assert.match(paths, /Machines → Start hosting/)
  assert.match(paths, /Get Linux setup command/)
  for (const file of ['./AddMachineModal.jsx', './web/WebShell.jsx']) {
    assert.match(read(file), /<MachinePaths onSetupLinux=/, file)
    assert.doesNotMatch(read(file), /rma\.sh\/#download/, `${file} keeps no steps of its own`)
  }
})

test('a one-time command is made only for a person who chose Linux', () => {
  const modal = read('./AddMachineModal.jsx')
  assert.match(modal, /if \(!linux \|\| minted\.current\) return/)
  assert.match(read('./web/WebShell.jsx'), /<AddMachineModal linux onClose=/)
  assert.match(read('./MachinesView.jsx'), /<AddMachineModal onClose=/)
})
