// The language of a file by its name. Each is loaded when it is first needed.

const legacy = async (load, name) => {
  const [{ StreamLanguage }, mode] = await Promise.all([import('@codemirror/language'), load()])
  return StreamLanguage.define(mode[name])
}
const js = (options) => () => import('@codemirror/lang-javascript').then(({ javascript }) => javascript(options))
const cpp = () => import('@codemirror/lang-cpp').then((m) => m.cpp())
const css = () => import('@codemirror/lang-css').then((m) => m.css())
const shell = () => legacy(() => import('@codemirror/legacy-modes/mode/shell'), 'shell')
const clike = (name) => () => legacy(() => import('@codemirror/legacy-modes/mode/clike'), name)

const BY_ENDING = [
  ['js mjs cjs jsx', js({ jsx: true })],
  ['ts mts cts', js({ typescript: true })],
  ['tsx', js({ typescript: true, jsx: true })],
  ['json jsonc webmanifest', () => import('@codemirror/lang-json').then((m) => m.json())],
  ['html htm vue svelte', () => import('@codemirror/lang-html').then((m) => m.html())],
  ['css scss less', css],
  ['md markdown mdx', () => import('@codemirror/lang-markdown').then((m) => m.markdown())],
  ['py pyi', () => import('@codemirror/lang-python').then((m) => m.python())],
  ['rs', () => import('@codemirror/lang-rust').then((m) => m.rust())],
  ['go', () => import('@codemirror/lang-go').then((m) => m.go())],
  ['java', () => import('@codemirror/lang-java').then((m) => m.java())],
  ['php', () => import('@codemirror/lang-php').then((m) => m.php())],
  ['c h cc cpp cxx hpp hh ino', cpp],
  ['sql', () => import('@codemirror/lang-sql').then((m) => m.sql())],
  ['xml svg plist csproj', () => import('@codemirror/lang-xml').then((m) => m.xml())],
  ['yml yaml', () => import('@codemirror/lang-yaml').then((m) => m.yaml())],
  ['toml lock', () => legacy(() => import('@codemirror/legacy-modes/mode/toml'), 'toml')],
  ['sh bash zsh fish env', shell],
  ['ps1 psm1', () => legacy(() => import('@codemirror/legacy-modes/mode/powershell'), 'powerShell')],
  ['rb', () => legacy(() => import('@codemirror/legacy-modes/mode/ruby'), 'ruby')],
  ['swift', () => legacy(() => import('@codemirror/legacy-modes/mode/swift'), 'swift')],
  ['lua', () => legacy(() => import('@codemirror/legacy-modes/mode/lua'), 'lua')],
  ['cs', clike('csharp')],
  ['kt kts', clike('kotlin')],
  ['scala', clike('scala')],
  ['dart', clike('dart')],
  ['ini cfg conf properties service', () => legacy(() => import('@codemirror/legacy-modes/mode/properties'), 'properties')],
  ['diff patch', () => legacy(() => import('@codemirror/legacy-modes/mode/diff'), 'diff')],
]
const ENDINGS = new Map(BY_ENDING.flatMap(([endings, load]) => endings.split(' ').map((ending) => [ending, load])))
const docker = () => legacy(() => import('@codemirror/legacy-modes/mode/dockerfile'), 'dockerFile')
const NAMES = new Map([
  ['dockerfile', docker], ['containerfile', docker], ['caddyfile', shell], ['makefile', shell], ['.bashrc', shell], ['.zshrc', shell], ['.profile', shell], ['.env', shell],
  ['nginx.conf', () => legacy(() => import('@codemirror/legacy-modes/mode/nginx'), 'nginx')],
  ['.gitconfig', ENDINGS.get('ini')], ['.npmrc', ENDINGS.get('ini')], ['.editorconfig', ENDINGS.get('ini')],
])

/** The CodeMirror language for a file name, or null for plain text. */
export async function languageOf(name) {
  const lower = name.toLowerCase()
  const load = NAMES.get(lower) ?? (lower.startsWith('.env.') ? shell : null) ?? ENDINGS.get(lower.split('.').at(-1))
  return load ? load() : null
}
