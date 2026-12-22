// Catalog tooling: finds every string the code shows, checks the catalogs
// against them, and helps fill the catalogs in. docs/i18n.md has the rules.
//
//   node scripts/i18n.mjs extract            write src/i18n/keys.json
//   node scripts/i18n.mjs check              every check below, exit 1 on a finding
//   node scripts/i18n.mjs scan [path...]     English that bypasses t()
//   node scripts/i18n.mjs stats              coverage per language
//   node scripts/i18n.mjs todo <code> [--chunk 300]   missing keys as JSON chunks
//   node scripts/i18n.mjs merge <code> <file>         check a chunk and merge it
//   node scripts/i18n.mjs review             write src/i18n/REVIEW.md
//   node scripts/i18n.mjs shell              write src/i18n/shell.json
//
// --root <dir> runs any of them on another tree. Source is read with the parser
// that builds the console, so comments and JSX text are never taken for calls.

import { existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { parseSync } from 'vite'

import { LANGUAGE_CODES } from '../src/i18n/languages.js'

const REPO = fileURLToPath(new URL('../', import.meta.url))

const readText = (path) => readFileSync(path, 'utf8')
const readJson = (path, fallback) => (existsSync(path) ? JSON.parse(readText(path)) : fallback)
const unix = (path) => path.replaceAll('\\', '/')

function walk(root, dir, match) {
  const base = join(root, dir)
  if (!existsSync(base)) return []
  return readdirSync(base, { recursive: true })
    .map((file) => `${dir}/${unix(String(file))}`)
    .filter((file) => match(file) && statSync(join(root, file)).isFile())
    .sort()
}

export const jsFiles = (root) => [
  ...walk(root, 'src', (f) => /\.jsx?$/.test(f) && !/\.test\.js$|\/fixtures\/|\.d\.ts$/.test(f)),
  ...(existsSync(join(root, 'public/sw.js')) ? ['public/sw.js'] : []),
]

const rustFiles = (root) => walk(root, 'src-tauri/src', (f) => f.endsWith('.rs'))

// ── Reading JavaScript ──────────────────────────────────────────────────────

function parse(file, source) {
  const result = parseSync(file, source, { lang: file.endsWith('.jsx') ? 'jsx' : 'js' })
  const failed = result.errors?.find((error) => error.severity !== 'Warning')
  if (failed) throw new Error(`${file}: ${failed.message}`)
  return result.program
}

function visit(node, fn, parent = null) {
  if (Array.isArray(node)) {
    for (const child of node) visit(child, fn, parent)
    return
  }
  if (!node || typeof node.type !== 'string') return
  fn(node, parent)
  for (const key of Object.keys(node)) {
    const value = node[key]
    if (value && typeof value === 'object') visit(value, fn, node)
  }
}

const CALLS = ['t', 'tn', 'N_']

// Local name to role, for the functions a file takes from the language layer.
// The service worker has no imports, so its names are its own.
function imported(file, program) {
  const names = new Map()
  if (file === 'public/sw.js') return new Map(CALLS.map((name) => [name, name]))
  // Inside src/i18n/ the layer is a sibling; everywhere else it is named.
  const layer = file.startsWith('src/i18n/') ? /^\.\/(index|boot)\.js$/ : /(^|\/)i18n\/(index|boot)\.js$/
  for (const node of program.body) {
    if (node.type !== 'ImportDeclaration' || !layer.test(node.source.value)) continue
    for (const specifier of node.specifiers) {
      if (specifier.type !== 'ImportSpecifier') continue
      const role = specifier.imported.name ?? specifier.imported.value
      if (CALLS.includes(role)) names.set(specifier.local.name, role)
    }
  }
  return names
}

// The literals an argument can be, or null for a value only known at run time.
// `bad` marks text put together on the spot, which no catalog can hold.
function literals(node) {
  if (!node) return { keys: [] }
  if (node.type === 'Literal' && typeof node.value === 'string') return { keys: [node.value] }
  if (node.type === 'TemplateLiteral') {
    return node.expressions.length ? { keys: [], bad: true } : { keys: [node.quasis[0].value.cooked] }
  }
  if (node.type === 'BinaryExpression' && node.operator === '+') return { keys: [], bad: true }
  if (node.type === 'ParenthesizedExpression') return literals(node.expression)
  const branches = node.type === 'ConditionalExpression' ? [node.consequent, node.alternate]
    : node.type === 'LogicalExpression' ? [node.left, node.right] : null
  if (!branches) return { keys: [] }
  const found = branches.map(literals)
  return { keys: found.flatMap((f) => f.keys), bad: found.some((f) => f.bad) }
}

function boundNames(pattern, out = []) {
  if (!pattern) return out
  if (pattern.type === 'Identifier') out.push(pattern.name)
  else if (pattern.type === 'ObjectPattern') for (const p of pattern.properties) boundNames(p.value ?? p.argument, out)
  else if (pattern.type === 'ArrayPattern') for (const p of pattern.elements) boundNames(p, out)
  else if (pattern.type === 'AssignmentPattern') boundNames(pattern.left, out)
  else if (pattern.type === 'RestElement') boundNames(pattern.argument, out)
  else if (pattern.type === 'FormalParameter') boundNames(pattern.pattern, out)
  return out
}

function declared(node) {
  if (node.type === 'VariableDeclarator') return boundNames(node.id)
  if (node.type === 'CatchClause') return boundNames(node.param)
  if (/Function|ArrowFunction/.test(node.type)) {
    const params = node.params?.items ?? node.params ?? []
    return [...boundNames(node.id), ...params.flatMap((p) => boundNames(p))]
  }
  return []
}

// What one JavaScript file asks of the catalogs.
export function scanSource(file, source) {
  const program = parse(file, source)
  const names = imported(file, program)
  const keys = []
  const problems = []
  if (!names.size) return { keys, problems, calls: false }
  visit(program.body, (node) => {
    for (const name of declared(node)) {
      if (names.has(name) && file !== 'public/sw.js') problems.push(`${file}: declares another \`${name}\`, which hides the imported one`)
    }
    if (node.type !== 'CallExpression' || node.callee.type !== 'Identifier') return
    const role = names.get(node.callee.name)
    if (!role) return
    const found = literals(node.arguments[role === 'tn' ? 1 : 0])
    if (found.bad) problems.push(`${file}: ${role}() is given text built on the spot; write one literal with {placeholders}`)
    for (const key of found.keys) keys.push({ key, plural: role === 'tn' })
  })
  return { keys, problems, calls: true }
}

// ── Reading Rust ────────────────────────────────────────────────────────────

// Rust without comments and without test modules; string literals are kept.
export function rustCode(source) {
  const plain = source.replace(
    /("(?:[^"\\]|\\[\s\S])*"|'(?:[^'\\\n]|\\.)')|\/\/[^\n]*|\/\*[\s\S]*?\*\//g,
    (match, literal) => literal ?? '',
  )
  let out = ''
  let from = 0
  const tests = /#\[cfg\(test\)\]\s*(?:pub\s+)?mod\s+\w+\s*\{/g
  for (let found = tests.exec(plain); found; found = tests.exec(plain)) {
    let depth = 1
    let at = tests.lastIndex
    const token = /"(?:[^"\\]|\\[\s\S])*"|'(?:[^'\\\n]|\\.)'|[{}]/g
    token.lastIndex = at
    for (let next = token.exec(plain); next && depth; next = token.exec(plain)) {
      if (next[0] === '{') depth++
      else if (next[0] === '}') depth--
      at = token.lastIndex
    }
    out += plain.slice(from, found.index)
    from = at
    tests.lastIndex = at
  }
  return out + plain.slice(from)
}

const RUST_STRING = String.raw`"((?:[^"\\]|\\[\s\S])*)"`
const unescapeRust = (value) => value
  .replace(/\\\n\s*/g, '')
  .replace(/\\u\{([0-9a-fA-F]+)\}/g, (_, hex) => String.fromCodePoint(Number.parseInt(hex, 16)))
  .replace(/\\(n|t|"|'|\\)/g, (_, c) => ({ n: '\n', t: '\t' })[c] ?? c)

export function scanRust(source) {
  const code = rustCode(source)
  if (!/\bi18n\b/.test(code)) return []
  const single = new RegExp(String.raw`(?<![\w.])(?:t|tf|n_)\(\s*${RUST_STRING}`, 'g')
  const plural = new RegExp(String.raw`(?<![\w.])tn\(\s*${RUST_STRING}\s*,\s*${RUST_STRING}`, 'g')
  return [
    ...[...code.matchAll(single)].map((m) => ({ key: unescapeRust(m[1]), plural: false })),
    ...[...code.matchAll(plural)].map((m) => ({ key: unescapeRust(m[2]), plural: true })),
  ]
}

// ── The tree ────────────────────────────────────────────────────────────────

// Every key, with the files using it, and what is wrong with how it is used.
export function extract(root = REPO) {
  const keys = new Map()
  const problems = []
  const calling = new Set()
  const add = (file, found) => {
    for (const { key, plural } of found) {
      const entry = keys.get(key) ?? { files: new Set(), plural: false, rust: false }
      entry.files.add(file)
      entry.plural ||= plural
      entry.rust ||= file.endsWith('.rs')
      keys.set(key, entry)
    }
  }
  for (const file of jsFiles(root)) {
    const source = readText(join(root, file))
    const scanned = scanSource(file, source)
    add(file, scanned.keys)
    problems.push(...scanned.problems)
    if (scanned.calls) calling.add(file)
  }
  for (const file of rustFiles(root)) add(file, scanRust(readText(join(root, file))))
  return { keys, problems, calling }
}

export const keyList = (keys) => Object.fromEntries(
  [...keys].sort(([a], [b]) => (a < b ? -1 : 1)).map(([key, entry]) => [key, [...entry.files].sort()]),
)

export function hand(root = REPO) {
  const dir = join(root, 'src/i18n')
  return {
    shipped: readJson(join(dir, 'shipped.json'), ['en']),
    glossary: readJson(join(dir, 'glossary.json'), {}),
    protectedNames: readJson(join(dir, 'protected.json'), { names: [], patterns: [] }),
    notText: readJson(join(dir, 'not-text.json'), {}),
  }
}

const catalogPath = (root, code) => join(root, 'src/i18n/catalogs', `${code}.json`)

export function catalogs(root = REPO) {
  const dir = join(root, 'src/i18n/catalogs')
  if (!existsSync(dir)) return []
  return readdirSync(dir).filter((name) => name.endsWith('.json')).sort()
    .map((name) => ({ code: name.slice(0, -5), catalog: readJson(join(dir, name)) }))
}

export const categories = (code) => new Intl.PluralRules(code).resolvedOptions().pluralCategories

// ── Checks on a translation ─────────────────────────────────────────────────

const placeholders = (text) => new Set([...text.matchAll(/\{(\w+)\}/g)].map((m) => m[1]))
const escaped = (value) => value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
// A whole word, for Latin text; a name next to Han or Thai text still counts.
const word = (value, flags = '') => new RegExp(`(?<![A-Za-z0-9])${escaped(value)}(?![A-Za-z0-9])`, flags)

function protectedIn(key, protectedNames) {
  const found = (protectedNames.names ?? []).filter((name) => word(name).test(key))
  for (const pattern of protectedNames.patterns ?? []) {
    found.push(...[...key.matchAll(new RegExp(pattern, 'g'))].map((m) => m[0].replace(/[.,:;)]+$/, '')))
  }
  return found
}

// True when nothing is left to translate once names, numbers and placeholders
// are taken out.
function onlyNames(key, protectedNames) {
  let rest = key.replace(/\{\w+\}/g, '')
  for (const name of protectedIn(key, protectedNames)) rest = rest.replaceAll(name, '')
  return !/\p{L}/u.test(rest)
}

// Glossary terms named by a key, longest first so "App account" is not also "App".
function termsIn(key, terms) {
  let rest = key
  const found = []
  for (const term of Object.keys(terms).sort((a, b) => b.length - a.length)) {
    const match = word(term, term === 'chat' ? 'gi' : 'g')
    if (!match.test(rest)) continue
    found.push(term)
    rest = rest.replace(word(term, term === 'chat' ? 'gi' : 'g'), ' ')
  }
  return found
}

// Everything wrong with one language's words for one key.
export function entryProblems(code, key, value, entry, { glossary = {}, protectedNames = {}, notText = {} } = {}) {
  const problems = []
  const say = (line) => problems.push(`${code}: ${JSON.stringify(key)} ${line}`)
  const wanted = placeholders(key)
  let forms
  if (typeof value === 'string') {
    forms = [value]
    const given = placeholders(value)
    if (given.size !== wanted.size || [...given].some((name) => !wanted.has(name))) say('does not keep the same {placeholders}')
  } else if (value && typeof value === 'object') {
    if (entry && !entry.plural) say('has plural forms but the code asks for one string')
    const has = Object.keys(value)
    const need = categories(code)
    if (has.length !== need.length || need.some((c) => !has.includes(c))) say(`needs exactly the plural forms ${need.join(', ')}`)
    forms = Object.values(value)
    if (forms.some((form) => typeof form !== 'string')) {
      say('has a plural form that is not text')
      return problems
    }
    if (forms.some((form) => [...placeholders(form)].some((name) => !wanted.has(name)))) say('adds a {placeholder} the English does not have')
  } else {
    say('is neither text nor plural forms')
    return problems
  }
  const words = glossary[code] ?? {}
  for (const form of forms) {
    if (!form.trim()) say('is empty')
    if (form.includes('\u2014')) say('has an em dash')
    if (/[!\uff01\u00a1]/.test(form)) say('has an exclamation mark')
    if (/harness/i.test(form)) say('says harness; on screen it is an App')
    for (const never of words.never ?? []) {
      if (form.toLowerCase().includes(never.toLowerCase())) say(`uses "${never}", which the glossary rules out`)
    }
    for (const name of protectedIn(key, protectedNames)) {
      if (!form.includes(name)) say(`must keep "${name}" as written`)
    }
    for (const term of termsIn(key, words.terms ?? {})) {
      const accepted = words.terms[term]
      if (!accepted.some((option) => form.toLowerCase().includes(option.toLowerCase()))) {
        say(`names ${term} with none of its glossary forms (${accepted.join(', ')})`)
      }
    }
    if (form === key && key.length > 5 && !onlyNames(key, protectedNames) && !notText.identical?.[code]?.[key]) {
      say('is the same as the English')
    }
  }
  return [...new Set(problems)]
}

// The subset the shell reads, for every catalog there is.
export function shellJson(root, keys) {
  const rust = [...keys].filter(([, entry]) => entry.rust).map(([key]) => key).sort()
  if (!rust.length) return null
  const out = {}
  for (const { code, catalog } of catalogs(root)) {
    out[code] = Object.fromEntries(rust.filter((key) => Object.hasOwn(catalog.strings, key)).map((key) => [key, catalog.strings[key]]))
  }
  return `${JSON.stringify(out, null, 2)}\n`
}

const matches = (file, pattern) =>
  new RegExp(`^${pattern.split('*').map(escaped).join('.*')}$`).test(file)

export function check(root = REPO) {
  const { keys, problems, calling } = extract(root)
  const rules = hand(root)
  const present = catalogs(root)
  for (const code of rules.shipped) {
    if (code === 'en') continue
    if (!present.some((c) => c.code === code)) problems.push(`${code}: is shipped without a catalog`)
  }
  for (const { code, catalog } of present) {
    if (code === 'en' || !LANGUAGE_CODES.includes(code) || catalog.language !== code || !catalog.strings) {
      problems.push(`${code}: is not a catalog for one of RMA's languages`)
      continue
    }
    for (const [key, value] of Object.entries(catalog.strings)) {
      const entry = keys.get(key)
      if (!entry) problems.push(`${code}: ${JSON.stringify(key)} is not used by the code any more`)
      else problems.push(...entryProblems(code, key, value, entry, rules))
    }
    if (rules.shipped.includes(code)) {
      for (const key of keys.keys()) {
        if (!Object.hasOwn(catalog.strings, key)) problems.push(`${code}: ${JSON.stringify(key)} is missing`)
      }
    }
  }
  // Text a model reads stays English.
  for (const file of calling) {
    if ((rules.notText.agentFacing ?? []).some((pattern) => matches(file, pattern))) {
      problems.push(`${file}: a model reads this text, so it is not translated`)
    }
  }
  const shell = shellJson(root, keys)
  const written = join(root, 'src/i18n/shell.json')
  const had = existsSync(written) ? readText(written).replaceAll('\r\n', '\n') : null
  if (shell !== had) problems.push('src/i18n/shell.json is out of date; run node scripts/i18n.mjs shell')
  return problems
}

// ── English outside t() ─────────────────────────────────────────────────────

const ATTRIBUTES = new Set(['aria-label', 'title', 'placeholder', 'alt', 'label'])
const hasLetter = (value) => /\p{L}/u.test(value)

export function scanEnglish(file, source, keys, notText = {}) {
  const program = parse(file, source)
  const names = imported(file, program)
  const allowed = notText.allow ?? {}
  const found = []
  const offend = (value, where) => {
    const text = value.trim()
    if (hasLetter(text) && !Object.hasOwn(allowed, text)) found.push(`${file}: ${where} ${JSON.stringify(text)}`)
  }
  const wrapped = new Set()
  const module = new Set()
  visit(program.body, (node, parent) => {
    if (node.type === 'CallExpression' && names.has(node.callee.name)) {
      for (const argument of node.arguments) visit(argument, (inner) => wrapped.add(inner))
    }
    if (/^(Import|Export)/.test(node.type) && node.source) module.add(node.source)
    if (parent?.type === 'JSXAttribute') module.add(node)
  })
  visit(program.body, (node) => {
    if (node.type === 'JSXText') offend(node.value, 'text')
    else if (node.type === 'JSXAttribute') {
      const name = node.name?.name
      if (ATTRIBUTES.has(name) && node.value?.type === 'Literal') offend(String(node.value.value), `${name}=`)
    } else if (node.type === 'JSXExpressionContainer' && node.expression?.type === 'Literal' && typeof node.expression.value === 'string') {
      if (!module.has(node)) offend(node.expression.value, 'text')
    } else if (node.type === 'Literal' && typeof node.value === 'string' && keys.has(node.value)) {
      if (!wrapped.has(node) && !module.has(node)) offend(node.value, 'a translated string written bare:')
    }
  })
  return found
}

export function scan(root = REPO, paths = null) {
  const rules = hand(root)
  const { keys } = extract(root)
  const checked = paths ?? rules.notText.checked ?? []
  return jsFiles(root)
    .filter((file) => checked.some((path) => file === path || file.startsWith(`${path.replace(/\/$/, '')}/`)))
    .flatMap((file) => scanEnglish(file, readText(join(root, file)), keys, rules.notText))
}

// ── Filling catalogs in ─────────────────────────────────────────────────────

const emptyCatalog = (code) => ({ language: code, strings: {}, reviewed: [] })

export function todo(code, { root = REPO, chunk = 300 } = {}) {
  const { keys } = extract(root)
  const have = readJson(catalogPath(root, code), emptyCatalog(code)).strings
  const missing = [...keys].sort(([a], [b]) => (a < b ? -1 : 1)).filter(([key]) => !Object.hasOwn(have, key))
    .map(([key, entry]) => ({ key, ...(entry.plural ? { plural: categories(code) } : {}), files: [...entry.files].sort() }))
  const chunks = []
  for (let i = 0; i < missing.length; i += chunk) chunks.push(missing.slice(i, i + chunk))
  return chunks
}

// Merges { "<key>": words } into the catalog, or changes nothing and says why.
export function merge(code, strings, { root = REPO } = {}) {
  if (code === 'en' || !LANGUAGE_CODES.includes(code)) return [`${code}: is not one of RMA's languages`]
  const { keys } = extract(root)
  const rules = hand(root)
  const problems = Object.entries(strings).flatMap(([key, value]) => (keys.has(key)
    ? entryProblems(code, key, value, keys.get(key), rules)
    : [`${code}: ${JSON.stringify(key)} is not used by the code`]))
  if (problems.length) return problems
  const path = catalogPath(root, code)
  const catalog = readJson(path, emptyCatalog(code))
  const all = { ...catalog.strings, ...strings }
  catalog.strings = Object.fromEntries(Object.keys(all).sort().map((key) => [key, all[key]]))
  // New words have not been read by anyone.
  catalog.reviewed = (catalog.reviewed ?? []).filter((key) => !Object.hasOwn(strings, key))
  mkdirSync(dirname(path), { recursive: true })
  writeFileSync(path, `${JSON.stringify(catalog, null, 2)}\n`)
  return []
}

export function review(root = REPO) {
  const lines = ['# Strings no native speaker has read', '', 'Generated by `node scripts/i18n.mjs review`.', '']
  for (const { code, catalog } of catalogs(root)) {
    const read = new Set(catalog.reviewed)
    const waiting = Object.keys(catalog.strings).filter((key) => !read.has(key)).sort()
    lines.push(`## ${code}: ${waiting.length}`, '', ...waiting.map((key) => `- ${JSON.stringify(key)}`), '')
  }
  return lines.join('\n')
}

export function stats(root = REPO) {
  const { keys } = extract(root)
  const { shipped } = hand(root)
  return LANGUAGE_CODES.filter((code) => code !== 'en').map((code) => {
    const strings = readJson(catalogPath(root, code), emptyCatalog(code)).strings
    const done = [...keys.keys()].filter((key) => Object.hasOwn(strings, key)).length
    return { code, done, total: keys.size, shipped: shipped.includes(code) }
  })
}

// ── Command line ────────────────────────────────────────────────────────────

function main(argv) {
  const args = [...argv]
  const option = (name, fallback) => {
    const at = args.indexOf(name)
    return at < 0 ? fallback : args.splice(at, 2)[1]
  }
  const root = resolve(option('--root', REPO))
  const chunk = Number(option('--chunk', 300))
  const [command, ...rest] = args
  const report = (problems, ok) => {
    console.log(problems.length ? problems.join('\n') : ok)
    if (problems.length) process.exitCode = 1
  }
  if (command === 'extract') {
    const { keys } = extract(root)
    writeFileSync(join(root, 'src/i18n/keys.json'), `${JSON.stringify(keyList(keys), null, 2)}\n`)
    console.log(`${keys.size} keys`)
  } else if (command === 'check') report(check(root), 'catalogs are in order')
  else if (command === 'scan') report(scan(root, rest.length ? rest : null), 'no English outside t()')
  else if (command === 'stats') {
    for (const s of stats(root)) console.log(`${s.code.padEnd(8)} ${s.done}/${s.total}${s.shipped ? ' shipped' : ''}`)
  } else if (command === 'todo' && LANGUAGE_CODES.includes(rest[0]) && chunk > 0) {
    console.log(JSON.stringify(todo(rest[0], { root, chunk }), null, 2))
  } else if (command === 'merge' && rest.length === 2) {
    report(merge(rest[0], readJson(resolve(rest[1]), {}), { root }), 'merged')
  } else if (command === 'review') writeFileSync(join(root, 'src/i18n/REVIEW.md'), review(root))
  else if (command === 'shell') {
    const shell = shellJson(root, extract(root).keys)
    if (shell) writeFileSync(join(root, 'src/i18n/shell.json'), shell)
    console.log(shell ? 'wrote src/i18n/shell.json' : 'no shell strings yet')
  } else {
    console.error('usage: node scripts/i18n.mjs extract|check|scan|stats|todo <code>|merge <code> <file>|review|shell')
    process.exitCode = 1
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) main(process.argv.slice(2))
