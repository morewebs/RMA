import assert from 'node:assert/strict'
import test from 'node:test'
import { SECRET_PATTERNS, secretTarget } from './secret.js'

test('each pattern matches through each field, whatever its case', () => {
  for (const pattern of SECRET_PATTERNS) {
    for (const field of ['file_path', 'path', 'command', 'pattern']) {
      assert.equal(secretTarget('Read', { [field]: `C:/A/${pattern.toUpperCase()}` }), pattern, `${pattern} ${field}`)
    }
  }
  assert.equal(secretTarget('Bash', { command: 'cat .env' }), '.env')
  assert.equal(secretTarget('Read', { file_path: 'src/.envrc' }), '.env')
})

test('only the first field that says anything is read', () => {
  assert.equal(secretTarget('Read', { file_path: 'a.txt', command: 'cat .env' }), null)
  assert.equal(secretTarget('Read', { file_path: '', command: 'cat .env' }), '.env')
})

test('a tool that does not read is never matched', () => {
  assert.equal(secretTarget('Write', { file_path: '.env' }), null)
  assert.equal(secretTarget('Read', null), null)
  assert.equal(secretTarget(null, { path: '.env' }), null)
})

test("OpenCode names what it touches in the request's resources, not in an input", () => {
  assert.equal(secretTarget('read', null, { resources: ['src/a.js', 'C:/app/.env'] }), '.env')
  assert.equal(secretTarget('bash', null, { resources: ['cat ~/.netrc'] }), '.netrc')
  assert.equal(secretTarget('edit', null, { resources: ['.env'] }), null)
  assert.equal(secretTarget('read', null, { resources: ['src/a.js'] }), null)
})
