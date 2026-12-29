import assert from 'node:assert/strict'
import test from 'node:test'
import { folderOf, nextTo, tabWord, tabWords } from './words.js'

const bash = (title) => tabWord({ title, shell: 'bash' })

test('a tab is called by the folder its shell is in, or the program in it', () => {
  assert.equal(bash('deploy@hetzner-1: /srv/shop-api'), 'shop-api')
  assert.equal(bash('deploy@hetzner-1:~/notes'), 'notes')
  assert.equal(bash('deploy@hetzner-1: ~'), 'Home')
  assert.equal(bash('MINGW64:/c/Users/ada/shop'), 'shop')
  assert.equal(bash('UCRT64:C:/Users/ada'), 'ada')
  assert.equal(bash('/'), '/')
  assert.equal(bash('vim tax.ts'), 'vim tax.ts')
  assert.equal(tabWord({ title: 'C:\\Users\\ada\\shop', shell: 'PowerShell' }), 'shop')
})

test("a program's own path says nothing, so the shell's name does", () => {
  assert.equal(tabWord({ title: 'C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe', shell: 'PowerShell' }), 'PowerShell')
  assert.equal(tabWord({ title: 'Administrator: C:\\Program Files\\PowerShell\\7\\pwsh.exe', shell: 'PowerShell 7' }), 'PowerShell 7')
  assert.equal(bash(''), 'bash')
  assert.equal(bash(null), 'bash')
})

test('where a terminal is, is what its shell says, or where it was opened', () => {
  assert.equal(folderOf({ title: 'ada@box: ~/shop/src', folder: '/home/ada/shop' }), '~/shop/src')
  assert.equal(folderOf({ title: 'vim tax.ts', folder: '/srv/shop' }), '/srv/shop')
  assert.equal(folderOf({ title: 'C:\\Windows\\cmd.exe', folder: 'C:\\work' }), 'C:\\work')
  assert.equal(folderOf({ title: null, folder: null }), null)
})

test('the next terminal starts where this one is, when the computer knows that place', () => {
  assert.equal(nextTo({ title: 'ada@box: ~/shop/src', folder: '/home/ada' }), '~/shop/src')
  assert.equal(nextTo({ title: 'vim tax.ts', folder: '/srv/shop' }), '/srv/shop')
  assert.equal(nextTo({ title: null, folder: null }), null)
  const windows = { windows: true }
  assert.equal(nextTo({ title: 'MINGW64:/c/Users/ada/shop', folder: 'C:\\Users\\ada' }, windows), 'C:/Users/ada/shop')
  assert.equal(nextTo({ title: 'MINGW64:/d', folder: null }, windows), 'D:/')
  assert.equal(nextTo({ title: 'MINGW64:~/shop', folder: null }, windows), '~/shop')
  assert.equal(nextTo({ title: 'MINGW64:/usr/bin', folder: 'C:\\work' }, windows), 'C:\\work')
  assert.equal(nextTo({ title: 'ada@pc: /srv', folder: 'C:\\work' }, windows), 'C:\\work', 'a place in WSL')
  assert.equal(nextTo({ title: 'C:\\work\\api', folder: 'C:\\work' }, windows), 'C:\\work\\api')
})

test('two tabs with one name are told apart', () => {
  const tabs = ['/srv/api', '/srv/web', '/home/ada/api'].map((title) => ({ title, shell: 'bash' }))
  assert.deepEqual(tabWords(tabs), ['api', 'web', 'api 2'])
})
