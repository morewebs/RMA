import assert from 'node:assert/strict'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import test from 'node:test'

import { categories, check, extract, merge, review, rustCode, scan, scanRust, stats, todo } from './i18n.mjs'

function tree(files) {
  const root = mkdtempSync(join(tmpdir(), 'rma-i18n-'))
  const put = (file, content) => {
    mkdirSync(dirname(join(root, file)), { recursive: true })
    writeFileSync(join(root, file), typeof content === 'string' ? content : JSON.stringify(content))
  }
  for (const [file, content] of Object.entries(files)) put(file, content)
  return { root, put, drop: () => rmSync(root, { recursive: true, force: true }) }
}

const APP = `
import { N_, t, tn } from './i18n/index.js'
// t('commented out')
export const KINDS = { done: N_('Finished') }
export default function View({ n, name, on }) {
  return (
    <p title={t(on ? 'On' : 'Off')}>
      It's {t('Hi {name}', { name })} {tn('{count} file', '{count} files', n)} {t(KINDS.done)}
    </p>
  )
}
`

function withTree(files, run) {
  const made = tree({ 'src/App.jsx': APP, ...files })
  try {
    run(made)
  } finally {
    made.drop()
  }
}

const french = (strings, extra = {}) => ({ language: 'fr', strings, reviewed: [], ...extra })
const GOOD = {
  Finished: 'Terminé',
  On: 'Activé',
  Off: 'Désactivé',
  'Hi {name}': 'Bonjour {name}',
  '{count} files': { one: '{count} fichier', many: '{count} de fichiers', other: '{count} fichiers' },
}

test('keys come from t, the plural of tn and N_, never from comments or JSX text', () => {
  withTree({ 'src/other.js': "const t = (x) => x\nt('not ours')\n" }, ({ root }) => {
    const { keys, problems } = extract(root)
    assert.deepEqual([...keys.keys()].sort(), ['Finished', 'Hi {name}', 'Off', 'On', '{count} files'])
    assert.equal(keys.get('{count} files').plural, true)
    assert.deepEqual(problems, [])
  })
})

test('the service worker needs no import', () => {
  withTree({ 'public/sw.js': "self.x = t('Open')\n" }, ({ root }) => assert.ok(extract(root).keys.has('Open')))
})

test('Rust keys ignore comments and test modules', () => {
  const source = `
use crate::i18n::{t, tf, tn, n_};
// t("comment")
fn a() { t("Open {x}"); tf("Say \\"hi\\"", &[]); n_("Quit"); crate::i18n::tn("one file", "{count} files", 2); format!("no"); }
#[cfg(test)]
mod tests {
    fn b() { t("only a test"); let _ = "}"; }
}
fn c() { t("after") }
`
  assert.deepEqual(scanRust(source).map((k) => k.key), ['Open {x}', 'Say "hi"', 'Quit', 'after', '{count} files'])
  assert.doesNotMatch(rustCode(source), /only a test|comment/)
})

test('a complete catalog passes', () => {
  withTree({ 'src/i18n/catalogs/fr.json': french(GOOD), 'src/i18n/shipped.json': ['en', 'fr'] }, ({ root }) => {
    assert.deepEqual(check(root), [])
  })
})

const PROTECTED = { names: ['RMA'], patterns: ['(?<![A-Za-z])(Ctrl|Shift)(\\+[^\\s,.)]+)+'] }
const GLOSSARY = { fr: { never: ['harnais'], terms: { Machine: ['machine', 'machines'] } } }

test('each rule catches what it is for', () => {
  const cases = [
    [{ Finished: 'Fini \u2014 voilà' }, /em dash/],
    [{ Finished: 'Fini !' }, /exclamation/],
    [{ Finished: 'Fini\uff01' }, /exclamation/],
    [{ Finished: '\u00a1Fini' }, /exclamation/],
    [{ Finished: 'Le Harness' }, /harness/],
    [{ Finished: 'Le harnais' }, /rules out/],
    [{ 'Hi {name}': 'Bonjour {nom}' }, /placeholders/],
    [{ '{count} files': { one: '{count} fichier', other: '{count} fichiers' } }, /exactly the plural forms/],
    [{ '{count} files': { one: '{n}', many: 'x', other: 'x' } }, /adds a \{placeholder\}/],
    [{ 'Open RMA on this Machine with Ctrl+K now': 'Ouvrir ici avec Ctrl+J' }, /keep "RMA"[\s\S]*keep "Ctrl\+K"[\s\S]*Machine/],
    [{ 'Untranslated sentence': 'Untranslated sentence' }, /same as the English/],
    [{ Gone: 'Parti' }, /not used/],
  ]
  for (const [strings, expected] of cases) {
    const calls = Object.keys(strings).filter((k) => k !== 'Gone').map((k) => `t(${JSON.stringify(k)})`).join('\n')
    withTree({
      'src/extra.js': `import { t } from './i18n/index.js'\n${calls}\n`,
      'src/i18n/protected.json': PROTECTED,
      'src/i18n/glossary.json': GLOSSARY,
      'src/i18n/catalogs/fr.json': french(strings),
    }, ({ root }) => assert.match(check(root).join('\n'), expected, JSON.stringify(strings)))
  }
})

test('short words, names alone and listed exceptions may stay English', () => {
  withTree({
    'src/extra.js': "import { t } from './i18n/index.js'\nt('Pause'); t('RMA {name}'); t('Notifications')\n",
    'src/i18n/protected.json': PROTECTED,
    'src/i18n/not-text.json': { identical: { fr: { Notifications: 'same word in French' } } },
    'src/i18n/catalogs/fr.json': french({ Pause: 'Pause', 'RMA {name}': 'RMA {name}', Notifications: 'Notifications' }),
  }, ({ root }) => assert.deepEqual(check(root), []))
})

test('a shipped language lacks nothing', () => {
  withTree({ 'src/i18n/shipped.json': ['en', 'fr', 'de'], 'src/i18n/catalogs/fr.json': french({ On: 'Activé' }) }, ({ root }) => {
    const found = check(root).join('\n')
    assert.match(found, /fr: "Off" is missing/)
    assert.match(found, /de: is shipped without a catalog/)
  })
})

test('shadowed t, built text and agent-facing calls are refused', () => {
  withTree({
    'src/a.js': "import { t } from './i18n/index.js'\nexport const f = ({ t }) => t\n",
    'src/b.js': "import { t } from './i18n/index.js'\nexport const g = (n) => t(`Ran ${n}`) + t('a' + n)\n",
    'src/agent.js': "import { t } from './i18n/index.js'\nt('Picked')\n",
    'src/i18n/not-text.json': { agentFacing: ['src/agent*'] },
  }, ({ root }) => {
    const found = check(root).join('\n')
    assert.match(found, /a\.js: declares another `t`/)
    assert.match(found, /b\.js: t\(\) is given text built on the spot/)
    assert.match(found, /agent\.js: a model reads this/)
  })
})

test('the shell file holds the Rust keys and is kept current', () => {
  withTree({
    'src-tauri/src/tray.rs': 'use crate::i18n::n_;\nfn t() { n_("On"); }\n',
    'src/i18n/catalogs/fr.json': french(GOOD),
  }, ({ root, put }) => {
    assert.match(check(root).join('\n'), /shell\.json is out of date/)
    put('src/i18n/shell.json', `${JSON.stringify({ fr: { On: 'Activé' } }, null, 2)}\n`.replaceAll('\n', '\r\n'))
    assert.deepEqual(check(root), [])
  })
})

test('todo lists what is missing and merge takes only a clean chunk', () => {
  withTree({}, ({ root }) => {
    const chunks = todo('fr', { root, chunk: 2 })
    assert.equal(chunks.length, 3)
    assert.deepEqual(chunks.flat().find((e) => e.key === '{count} files').plural, categories('fr'))
    assert.match(merge('fr', { On: 'Oui !' }, { root }).join('\n'), /exclamation/)
    assert.equal(todo('fr', { root }).flat().length, 5)
    assert.deepEqual(merge('fr', GOOD, { root }), [])
    assert.deepEqual(todo('fr', { root }), [])
    const written = JSON.parse(readFileSync(join(root, 'src/i18n/catalogs/fr.json'), 'utf8'))
    assert.deepEqual(Object.keys(written.strings), Object.keys(GOOD).sort())
    assert.match(review(root), /## fr: 5\n[\s\S]*- "On"/)
    assert.deepEqual(stats(root).find((s) => s.code === 'fr'), { code: 'fr', done: 5, total: 5, shipped: false })
    assert.match(merge('en', {}, { root }).join(), /not one of/)
  })
})

test('the scanner finds English that bypasses t()', () => {
  const view = `
import { N_, t } from './i18n/index.js'
const table = { a: N_('Allow') }
export default () => (
  <div className="x" aria-label="Close panel" title={t('Fine')}>
    Loose words {'More words'} {t('Fine')} · {['Allow']}
    <input placeholder="Type here" alt="RMA" />
  </div>
)
`
  withTree({ 'src/View.jsx': view, 'src/i18n/not-text.json': { checked: ['src/View.jsx'], allow: { RMA: 'brand' } } }, ({ root }) => {
    const found = scan(root)
    for (const text of ['Close panel', 'Loose words', 'More words', 'Type here', '"Allow"']) {
      assert.ok(found.some((line) => line.includes(text)), text)
    }
    assert.equal(found.length, 5, found.join('\n'))
  })
})
