import assert from 'node:assert/strict'
import test from 'node:test'
import {
  SKILLS_STORAGE_KEY,
  createSkillsClient,
  filterSkills,
  loadLocalSkills,
  parseSkillFrontmatter,
  removeSkillFromList,
  saveLocalSkills,
  toggleSkillInList,
  validateSkillInstallDraft,
} from './skills.js'

function memoryStorage() {
  const map = new Map()
  return {
    getItem: (key) => (map.has(key) ? map.get(key) : null),
    setItem: (key, value) => map.set(key, String(value)),
    removeItem: (key) => map.delete(key),
  }
}

test('parseSkillFrontmatter extracts name, description, and markdown body', () => {
  const parsed = parseSkillFrontmatter(
    '---\nname: code-review\ndescription: "Check diffs for real bugs"\n---\n# Steps\nRead changed files first.\n',
  )
  assert.equal(parsed.name, 'code-review')
  assert.equal(parsed.description, 'Check diffs for real bugs')
  assert.equal(parsed.body, '# Steps\nRead changed files first.')

  const plain = parseSkillFrontmatter('# Just Markdown')
  assert.equal(plain.name, null)
  assert.equal(plain.body, '# Just Markdown')
})

test('validateSkillInstallDraft rejects traversal, non-HTTPS URLs, and credentials in URLs', () => {
  assert.equal(validateSkillInstallDraft({ sourceType: 'folder', source: '../escape' }).ok, false)
  assert.equal(validateSkillInstallDraft({ sourceType: 'url', source: 'http://example.com/skill' }).ok, false)
  assert.equal(validateSkillInstallDraft({ sourceType: 'url', source: 'https://user:pass@example.com/skill' }).ok, false)

  const okFolder = validateSkillInstallDraft({
    sourceType: 'folder',
    source: 'C:/Users/dev/.agents/skills/tdd',
    scope: 'project',
  })
  assert.equal(okFolder.ok, true)
  assert.equal(okFolder.skill.scope, 'project')
  assert.equal(okFolder.skill.name, 'tdd')

  const okUrl = validateSkillInstallDraft({
    sourceType: 'url',
    source: 'https://github.com/org/skills/blob/main/review/SKILL.md',
    name: 'PR Review',
  })
  assert.equal(okUrl.ok, true)
  assert.equal(okUrl.skill.source_type, 'url')
})

test('filterSkills, toggle, remove, and local fallback client behave cleanly', async () => {
  const storage = memoryStorage()
  storage.setItem(SKILLS_STORAGE_KEY, '{corrupt')
  assert.deepEqual(loadLocalSkills(storage), [])

  const initial = [
    { id: 'global-tdd', name: 'TDD', description: 'Write failing test first', scope: 'global', enabled: true },
    { id: 'proj-sql', name: 'SQL Safety', description: 'Check migrations', scope: 'project', project_id: 'p1', enabled: false },
  ]
  assert.equal(saveLocalSkills(initial, storage), true)
  assert.equal(loadLocalSkills(storage).length, 2)

  assert.deepEqual(filterSkills(initial, { scope: 'global' }).map((s) => s.id), ['global-tdd'])
  assert.deepEqual(filterSkills(initial, { query: 'migrations' }).map((s) => s.id), ['proj-sql'])

  const toggled = toggleSkillInList(initial, 'proj-sql')
  assert.equal(toggled.find((s) => s.id === 'proj-sql').enabled, true)
  assert.equal(removeSkillFromList(toggled, 'global-tdd').length, 1)

  const missingApi = {
    ready: true,
    call: async () => {
      const err = new Error('404')
      err.status = 404
      throw err
    },
  }
  const client = createSkillsClient({ api: missingApi, storage })
  const listed = await client.list()
  assert.equal(listed.source, 'local-fallback')
  const updated = await client.toggle('global-tdd', false, listed.skills)
  assert.equal(updated.source, 'local-fallback')
  assert.equal(updated.skills.find((s) => s.id === 'global-tdd').enabled, false)

  // Another machine's page never shows or changes what this computer keeps.
  const theirs = createSkillsClient({ api: missingApi, storage, own: false })
  assert.deepEqual(await theirs.list(), { source: 'too-old', skills: [] })
  await assert.rejects(theirs.toggle('global-tdd', true, listed.skills))
  assert.deepEqual((await createSkillsClient({ storage, own: false }).list()).skills, [])
})
