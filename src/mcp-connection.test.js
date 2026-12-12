import test from 'node:test'
import assert from 'node:assert/strict'
import { connection, splitArgs, templateDraft } from './mcp-connection.js'

test('arguments preserve quoted spaces, empty values and Windows paths', () => {
  assert.deepEqual(splitArgs(String.raw`-y "C:\My Files\a" ''`), ['-y', 'C:\\My Files\\a', ''])
  assert.throws(() => splitArgs('"unfinished'))
})

test('changing transport cannot forward local secrets or unsupported options', () => {
  const draft = { transport: 'sse', url: 'https://example.org/sse', protocol: '2025-03-26',
    env: [['KEY','local']], headers: [['Authorization','Bearer demo']], args: 'local', scope: 'machine' }
  const result = connection(draft)
  assert.deepEqual(result.values, {Authorization:'Bearer demo'})
  assert.equal(result.protocol, undefined)
  assert.deepEqual(result.args, [])
  assert.throws(() => connection({...draft, headers:[['a','v'],['A','v']]}))
  assert.throws(() => connection({...draft, url:'file:///tmp'}))
  assert.throws(() => connection({...draft, timeout:'-1'}))
})

test('a shared template requires a fresh project choice and local credentials', () => {
  const args = ['-y', 'a "quoted" folder', "it's mine", '']
  const draft = templateDraft({ name: 'Notes', command: 'node', required: ['API_KEY'],
    connection: { transport: 'stdio', project: 'elsewhere', args, values: { API_KEY: 'ignore' } } })
  assert.equal(draft.scope, 'project_local')
  assert.equal(draft.project, undefined)
  assert.deepEqual(draft.env, [['API_KEY', '']])
  assert.throws(() => connection(draft))
  draft.env[0][1] = 'local'
  assert.deepEqual(connection(draft).args, args)
})
