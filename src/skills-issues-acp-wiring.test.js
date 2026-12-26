import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'

const OWNED_FILES = [
  'skills.js',
  'SkillsView.jsx',
  'skills.test.js',
  'issues.js',
  'IssuesView.jsx',
  'issues.test.js',
  'issues-project.js',
  'issues-project.test.js',
  'acp-manager.js',
  'AcpManagerSection.jsx',
  'QuotaBar.jsx',
  'acp-quota.test.js',
  'overhaul-panels.css',
  'skills-issues-acp-wiring.test.js',
]

const OWNED_JSX = [
  'SkillsView.jsx',
  'IssuesView.jsx',
  'AcpManagerSection.jsx',
  'QuotaBar.jsx',
]

const read = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')

test('zero em dashes across all 12 skills, issues, ACP, and quota files', () => {
  for (const file of OWNED_FILES) {
    assert.doesNotMatch(read(file), /\u2014/, `${file} must not contain em dashes`)
  }
})

test('user-facing JSX copy uses App (never harness) and avoids native <select>', () => {
  for (const file of OWNED_JSX) {
    const src = read(file)
    assert.doesNotMatch(src, /<select\b/, `${file} must use PickerMenu, not native <select>`)
    const jsxStart = src.indexOf('return (')
    assert.ok(jsxStart >= 0, `${file} renders JSX`)
    const jsxBody = src.slice(jsxStart)
    for (const match of jsxBody.matchAll(/(?<!=)>([^<>{]+)</g)) {
      const text = match[1].trim()
      if (!text) continue
      assert.doesNotMatch(
        text,
        /\bharness(es)?\b/i,
        `${file} user-facing text must say App, found: "${text}"`,
      )
    }
  }
})

test('views follow console error-copy, Toggle, PickerMenu, row-confirm, and StrictMode contracts', () => {
  const skillsView = read('SkillsView.jsx')
  assert.match(skillsView, /import Toggle from '\.\/Toggle\.jsx'/)
  assert.match(skillsView, /import \{ errorCopy \} from '\.\/error-copy\.js'/)
  assert.match(skillsView, /import \{ armRow, clearRow, rowIsArmed \} from '\.\/row-confirm\.js'/)
  assert.match(skillsView, /skillsRef\.current = next/)

  const issuesView = read('IssuesView.jsx')
  assert.match(issuesView, /import PickerMenu from '\.\/PickerMenu\.jsx'/)
  assert.match(issuesView, /aria-haspopup="listbox"/)
  assert.match(issuesView, /import \{ errorCopy \} from '\.\/error-copy\.js'/)
  assert.match(issuesView, /Start chat from issue/)
  assert.match(issuesView, /Start a chat to fix the failing checks/)
  assert.match(issuesView, /Start a chat to address the review comments/)
  assert.doesNotMatch(issuesView, /for this repository|Sent /, 'the page names its project and claims nothing it did not do')

  const acpView = read('AcpManagerSection.jsx')
  assert.match(acpView, /import \{ HarnessMark \} from '\.\/brand-marks\.jsx'/)
  assert.match(acpView, /import \{ errorCopy \} from '\.\/error-copy\.js'/)
  assert.match(acpView, /import \{ armRow, clearRow, rowIsArmed \} from '\.\/row-confirm\.js'/)
  assert.match(acpView, /configsRef\.current = next/)

  const quotaView = read('QuotaBar.jsx')
  assert.match(quotaView, /import \{ HarnessMark \} from '\.\/brand-marks\.jsx'/)
  assert.match(quotaView, /role="progressbar"/)
  assert.match(quotaView, /never auto-hops between personal accounts/)
})

test('overhaul-panels.css uses dark tokens, zero drop shadows, and dual reduced-motion guards', () => {
  const css = read('overhaul-panels.css')
  assert.match(css, /var\(--bg-app\)/)
  assert.match(css, /var\(--bg-side\)/)
  assert.match(css, /var\(--accent\)/)
  assert.match(css, /var\(--green\)/)
  assert.match(css, /var\(--red\)/)
  assert.doesNotMatch(css, /box-shadow/)
  assert.match(css, /@media \(prefers-reduced-motion: no-preference\)/)
  assert.match(css, /@media \(prefers-reduced-motion: reduce\)/)
  assert.match(css, /html\[data-reduce-motion\]/)
})
