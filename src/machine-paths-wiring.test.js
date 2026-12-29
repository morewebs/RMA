// How a computer joins, on the web console's first page and in Add a machine.

import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')

test('the first page names the app and the command, and a button that exists', () => {
  const paths = read('./MachinePaths.jsx')
  assert.match(paths, /<strong>Keep it available<\/strong>/)
  assert.match(read('./features/machines/MachinePage.jsx'), /'Keep it available'/)
  assert.match(paths, /Get the command/)
  assert.match(read('./web/WebShell.jsx'), /<MachinePaths onSetupLinux=/)
})

test('a one-time command is made only by the press that copies it', () => {
  const paste = read('./features/machines/PasteCommand.jsx')
  assert.equal(paste.match(/createEnrollment\(\)/g).length, 1)
  assert.match(paste, /const show = async [\s\S]*?createEnrollment\(\)/)
  assert.match(paste, /onClick=\{\(\) => show\(id\)\}/)
})
