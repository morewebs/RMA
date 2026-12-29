import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { createViewRequest } from './view-request.js'
import { wordsFor } from './page-machine.js'

const source = (name) => readFileSync(new URL(name, import.meta.url), 'utf8').replaceAll('\r\n', '\n')

test('a page about another machine does not call it this computer', () => {
  assert.equal(wordsFor(true, 'Works only on this computer.'), 'Works only on this machine.')
  assert.equal(wordsFor(true, 'This computer'), 'This machine')
  assert.equal(wordsFor(false, 'This computer'), 'This computer')
  assert.equal(wordsFor(true, undefined), undefined)
})

test('a staged request can be seen without collecting it', () => {
  const request = createViewRequest()
  assert.equal(request.waiting(), false)
  request.send('rule-1')
  assert.equal(request.waiting(), true)
  assert.equal(request.take(), 'rule-1')
  assert.equal(request.waiting(), false)
})

test('Skills, Plugins, Memory and Automations share one machine choice on a computer', () => {
  const app = source('./App.jsx')
  for (const page of ['PluginsView', 'SkillsView', 'MemoryView', 'AutomationsView']) {
    assert.match(app, new RegExp(`<PageMachineContent[^>]*>\\s*<${page}`), page)
  }
  assert.match(app, /isMobile \|\| mode !== 'cloud' \? \[\]/, 'only in Cloud')
  assert.match(app, /if \(next === 'local'\) setPageMachine\(null\)/, 'Local is this computer')
  assert.match(app, /if \(ruleRequest\.waiting\(\) \|\| jobWaiting\(\)\) setPageMachine\(null\)/, 'a rule asked for is this computer\'s')
  for (const page of ['SkillsPluginsPage', 'MemoryView', 'AutomationsView']) {
    assert.match(source(`./${page}.jsx`), /<PageMachinePicker \/>/, page)
  }
})

test('folders for another machine come from that machine, never from this one\'s dialog', () => {
  assert.match(source('./InstallPluginModal.jsx'), /const nativeDialog = canPickFolder && !scopedMachine/)
  assert.match(source('./PluginMarketplaces.jsx'), /if \(scopedMachine\) return setPickingFolder\(true\)/)
})
