import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { defaultIssueProject, issueProjects, readIssueProject, rememberIssueProject } from './issues-project.js'

const choices = issueProjects([
  { machine: null, name: 'this computer', projects: [{ id: 'a', folders: ['/work/atlas'] }, { id: 'gone', folders: [] }] },
  { machine: 'server', name: 'Server', projects: [{ id: 'a', folders: ['/work/atlas'] }, { id: 'b', folders: ['/work/billing'] }] },
])

test('one project per folder and machine, and none without a folder', () => {
  assert.deepEqual(choices.map(({ name, machine }) => [name, machine]), [['atlas', null], ['atlas', 'server'], ['billing', 'server']])
  assert.equal(new Set(choices.map(({ key }) => key)).size, 3)
})

test('the page opens on the project of the latest chat', () => {
  const chats = [
    { workspace: '/work/atlas', last_prompt_at: 10 },
    { workspace: '/work/atlas', executor: 'server', last_prompt_at: 30 },
    { workspace: '/elsewhere', last_prompt_at: 40 },
  ]
  assert.equal(defaultIssueProject(choices, chats, 'here').machine, 'server')
  assert.equal(defaultIssueProject(choices, [{ workspace: '/work/atlas', executor: 'here' }], 'here').machine, null)
  assert.equal(defaultIssueProject(choices, []), choices[0])
  assert.equal(defaultIssueProject([], chats), null)
})

test('each machine page keeps its own last project', () => {
  const saved = new Map()
  const storage = { getItem: (key) => saved.get(key) ?? null, setItem: (key, value) => saved.set(key, value) }
  rememberIssueProject(storage, 'all', choices[2].key)
  rememberIssueProject(storage, 'server', choices[1].key)
  assert.equal(readIssueProject(storage, 'all'), choices[2].key)
  assert.equal(readIssueProject(storage, 'server'), choices[1].key)
  assert.equal(readIssueProject(storage, 'laptop'), null)
  assert.equal(readIssueProject({ getItem: () => '{broken' }, 'all'), null)
  assert.equal(readIssueProject(undefined, 'all'), null)
})

test('a chat from an issue starts in that project, on its machine', () => {
  for (const file of ['./App.jsx', './web/WebShell.jsx']) {
    const shell = readFileSync(new URL(file, import.meta.url), 'utf8')
    assert.match(shell, /onStartChat=\{launchPromptInNewChat\}\s+onAddProject=\{addProject\}/, file)
    assert.match(shell, /id: project\.id, target: project\.machine, nonce: Date\.now\(\), leafId/, file)
  }
})
