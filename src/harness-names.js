// The product's names for the harnesses the daemon can drive. Harness
// ids are stable; display names are the harnesses' own spellings. Each
// harness's real brand mark lives in brand-marks.jsx.

// These Apps speak ACP natively. Keep their names available even when a
// synced chat's machine is offline.
const ACP_NAMES = {
  gemini: 'Gemini CLI',
  auggie: 'Auggie',
  qwen: 'Qwen Code',
  kimi: 'Kimi Code',
  kiro: 'Kiro CLI',
  devin: 'Devin CLI',
  copilot: 'GitHub Copilot',
  'cursor-agent': 'Cursor Agent',
  fx: 'FX',
  droid: 'Factory Droid',
  codebuddy: 'CodeBuddy Code',
  goose: 'Goose',
}

export const nativeAcp = (id) => Object.hasOwn(ACP_NAMES, id)

const NAMES = {
  claude: 'Claude Code',
  codex: 'Codex',
  grok: 'Grok Build',
  pi: 'Pi Agent',
  opencode: 'OpenCode',
  agy: 'Antigravity',
  kilo: 'Kilo Code',
  muse: 'Muse Code',
  freehand: 'Freehand',
  ...ACP_NAMES,
}

export const BUILT_IN_APPS = Object.freeze(Object.keys(NAMES))

// Apps RMA runs but does not call finished yet. Freehand has no Windows version
// of its own, so RMA runs it through WSL there: it leaves this list when
// Microsoft ships one. Muse Code was built from Meta's published protocol and
// not yet used with a real sign-in: it leaves when it has been. The name stays
// the App's own; the tag is drawn beside it (BetaTag.jsx, and `tag` on a
// PickerMenu item).
const BETA = new Set(['freehand', 'muse'])

export function appTag(id) {
  return BETA.has(id) ? 'Beta' : null
}

export function harnessName(id) {
  return NAMES[id] ?? id
}

const written = (value) => (typeof value === 'string' && value.trim() ? value.trim() : null)

// The name to print for a harness when the console holds more than an id.
// The map above stays first because the built-in spellings are the product's
// own; a daemon that words one of them differently does not rename it
// here. A harness this build has no name for is one an installed plugin
// provides, and there the daemon's own `name` is the truth - on the
// harness object itself, or in the capabilities list when only the id is
// at hand. With neither, the id prints as it came, which is still
// something a person can read.
export function harnessLabel(harnessOrId, harnesses = null) {
  const id = typeof harnessOrId === 'string' ? harnessOrId : (harnessOrId?.id ?? null)
  if (id != null && Object.hasOwn(NAMES, id)) return NAMES[id]
  const own = written(harnessOrId && typeof harnessOrId === 'object' ? harnessOrId.name : null)
  if (own) return own
  if (id != null && Array.isArray(harnesses)) {
    const named = written(harnesses.find((h) => h && h.id === id)?.name)
    if (named) return named
  }
  return id
}
