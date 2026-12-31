// Canonical RMA permission modes exposed in the UI for every App.
// Regardless of what the underlying App calls its modes on the wire,
// RMA translates them into these four modes plus Auto where the
// underlying App supports AI-reviewed per-command permissions.

export const CANONICAL_PERMISSION_MODES = Object.freeze([
  Object.freeze({
    id: 'manual',
    label: 'Manual',
    description: 'Always ask before making changes',
  }),
  Object.freeze({
    id: 'accept_edits',
    label: 'Accept edits',
    description: 'Automatically accept all file edits',
  }),
  Object.freeze({
    id: 'plan',
    label: 'Plan',
    description: 'Create a plan before making changes',
  }),
  Object.freeze({
    id: 'auto',
    label: 'Auto',
    description: 'Let AI review permissions per command',
  }),
  Object.freeze({
    id: 'bypass_permissions',
    label: 'Bypass permissions',
    description: 'Accepts all permissions',
  }),
])

const BY_ID = new Map(CANONICAL_PERMISSION_MODES.map((mode) => [mode.id, mode]))

// Preference order when an older daemon or plugin advertises multiple native
// words that collapse into the same canonical RMA permission mode.
const WIRE_PREFERENCE = {
  manual: ['manual', 'default', 'untrusted', 'ask', 'on-failure'],
  accept_edits: ['accept_edits', 'acceptEdits', 'accept-edits', 'on-request'],
  plan: ['plan', 'plan_only', 'plan-only', 'read-only'],
  auto: ['auto', 'auto_review', 'auto-review'],
  bypass_permissions: ['bypass_permissions', 'bypassPermissions', 'never', 'dontAsk', 'bypass'],
}

function rowWord(entry) {
  if (typeof entry === 'string') return entry.trim()
  if (entry && typeof entry.w === 'string') return entry.w.trim()
  return ''
}

function rowLabel(entry) {
  if (entry && typeof entry.l === 'string') return entry.l.trim()
  return ''
}

function isBypassLabel(label) {
  const lower = label.toLowerCase()
  return (
    lower.includes('bypass') ||
    lower.includes('skip approval') ||
    lower.includes('never ask') ||
    lower.includes('without asking') ||
    lower.includes('full access') ||
    lower.includes('accepts all')
  )
}

function rawWordIsExplicitBypass(word) {
  switch (word.trim().toLowerCase()) {
    case 'bypass_permissions':
    case 'bypass-permissions':
    case 'bypasspermissions':
    case 'bypass':
    case 'never':
    case 'dontask':
    case 'dont_ask':
    case 'dont-ask':
    case 'full_access':
    case 'full-access':
    case 'danger-full-access':
    case 'yolo':
      return true
    default:
      return false
  }
}

/**
 * Translate any canonical or native App permission word into its canonical
 * RMA permission id (`manual`, `accept_edits`, `plan`, `auto`, or
 * `bypass_permissions`), or `null` when unrecognized.
 */
export function canonicalPermissionId(word, row = null, allRows = null) {
  const clean = typeof word === 'string' ? word.trim().toLowerCase() : ''
  if (planBase(clean)) return 'plan'
  const label = rowLabel(row)
  switch (clean) {
    case 'manual':
    case 'default':
    case 'untrusted':
    case 'on-failure':
    case 'on_failure':
    case 'ask':
    case 'ask-first':
    case 'ask_first':
    case 'ask_for_approval':
      return 'manual'
    case 'accept_edits':
    case 'accept-edits':
    case 'acceptedits':
    case 'apply_edits':
    case 'apply-edits':
    case 'on-request':
    case 'on_request':
      return 'accept_edits'
    case 'plan':
    case 'plan_only':
    case 'plan-only':
    case 'read-only':
    case 'read_only':
    case 'readonly':
      return 'plan'
    case 'auto':
    case 'auto_review':
    case 'auto-review':
    case 'auto-approve':
    case 'auto_approve': {
      // A plugin manifest that labels `auto` as "Run without asking" without
      // a separate bypass option is describing Bypass permissions, not
      // AI-reviewed per-command Auto mode.
      const hasSeparateBypass = Array.isArray(allRows) && allRows.some((other) => {
        const w = rowWord(other)
        return w && w.toLowerCase() !== clean && rawWordIsExplicitBypass(w)
      })
      if (label && isBypassLabel(label) && !hasSeparateBypass) {
        return 'bypass_permissions'
      }
      return 'auto'
    }
    case 'bypass_permissions':
    case 'bypass-permissions':
    case 'bypasspermissions':
    case 'bypass':
    case 'never':
    case 'dontask':
    case 'dont_ask':
    case 'dont-ask':
    case 'full_access':
    case 'full-access':
    case 'danger-full-access':
    case 'yolo':
      return 'bypass_permissions'
    default:
      break
  }

  if (label) {
    const lower = label.toLowerCase()
    if (lower.includes('plan')) return 'plan'
    if (lower.includes('accept edit') || lower.includes('apply edit')) return 'accept_edits'
    if (isBypassLabel(lower)) return 'bypass_permissions'
    if (lower.includes('ai review') || lower.includes('auto review')) return 'auto'
    if (lower.includes('ask') || lower.includes('manual')) return 'manual'
  }
  return null
}

function wireRank(canonical, word) {
  const list = WIRE_PREFERENCE[canonical] ?? []
  const index = list.indexOf(word)
  return index >= 0 ? index : list.length + 1
}

/**
 * Translate a harness's `permission_modes` capability list into the canonical
 * picker rows (`{ id, canonical, name, detail, wireWords }`) in RMA's
 * standard display order.
 */
export function permissionModeItems(rawModes) {
  const rows = Array.isArray(rawModes) ? rawModes : []
  if (rows.some((row) => row?.native === true)) {
    return rows.filter((row) => row?.native === true && rowWord(row)).map((row) => ({
      id: rowWord(row),
      name: rowLabel(row) || rowWord(row),
      detail: row.d,
      wireWords: [rowWord(row)],
    }))
  }
  const buckets = new Map()
  for (const row of rows) {
    const word = rowWord(row)
    if (!word) continue
    const canonical = canonicalPermissionId(word, row, rows)
    if (!canonical) continue
    let bucket = buckets.get(canonical)
    if (!bucket) {
      bucket = { bestWord: word, wireWords: [word] }
      buckets.set(canonical, bucket)
    } else {
      if (!bucket.wireWords.includes(word)) bucket.wireWords.push(word)
      if (wireRank(canonical, word) < wireRank(canonical, bucket.bestWord)) {
        bucket.bestWord = word
      }
    }
  }
  return CANONICAL_PERMISSION_MODES.filter((mode) => buckets.has(mode.id)).map((mode) => {
    const bucket = buckets.get(mode.id)
    // What this App does in the mode, where it differs: some cannot ask.
    const own = rows.find((row) => rowWord(row) === mode.id)?.d
    return {
      id: bucket.bestWord,
      canonical: mode.id,
      name: mode.label,
      detail: (typeof own === 'string' && own.trim()) || mode.description,
      wireWords: bucket.wireWords,
    }
  })
}

const planBase = (word) => /^plan\+(manual|accept_edits|auto|bypass_permissions)$/.exec(word)?.[1]
export const hasPlanToggle = (rows) => rows?.some?.((row) => row?.plan_toggle && rowWord(row) === 'plan')

// A row's id is what choosing it sends, not necessarily what it represents:
// with Plan checked a policy changes the base, and Plan restores the base.
export function permissionChoices(rows, current) {
  const items = permissionModeItems(rows)
  const plan = items.find((item) => item.canonical === 'plan')
  if (!plan || !hasPlanToggle(rows)) return items
  const policies = items.filter((item) => item !== plan)
  const planning = current === 'plan' || Boolean(planBase(current))
  const base = planBase(current) ?? (current === 'plan' ? 'manual' : current)
  const restore = policies.find((item) => item.id === base)?.id ?? 'manual'
  return [
    ...policies.map((item) => ({
      ...item,
      id: planning ? 'plan+' + item.id : item.id,
      checked: item.id === base,
      ...(planning && item.id === 'bypass_permissions' ? { detail: 'Skip approvals for read-only research' } : {}),
    })),
    { ...plan, id: planning ? restore : 'plan+' + restore, checked: planning, toggle: true, detail: null },
  ]
}

/**
 * Resolve any saved/stored permission word (canonical or legacy native) to the
 * matching wire word offered by `rawModes`, or `null` if that harness does not
 * offer that mode.
 */
export function resolvePermissionWord(rawModes, savedWord) {
  if (!savedWord || typeof savedWord !== 'string') return null
  const trimmed = savedWord.trim()
  if (!trimmed) return null
  const items = permissionModeItems(rawModes)
  const exact = items.find((item) => item.id === trimmed || item.wireWords.includes(trimmed))
  if (exact) return exact.id
  const base = planBase(trimmed)
  if (base && hasPlanToggle(rawModes) && items.some((item) => item.id === base)) return trimmed
  const canonical = canonicalPermissionId(trimmed)
  if (!canonical) return null
  return items.find((item) => item.canonical === canonical)?.id ?? null
}

// The spellings Apps had for the shared modes before there were shared words.
// Codex's `never` and Claude Code's `dontAsk` are not here: they ask nothing
// and still refuse, which is less than Bypass allows.
const SAME_MODE = { default: 'manual', acceptEdits: 'accept_edits', bypassPermissions: 'bypass_permissions' }

/**
 * A chat's permission, for something new that starts from its setup: a preset,
 * an automation, another chat. The daemon carries it by the same rule
 * (supervisor/permissions.rs), so it never comes out as more than was chosen.
 */
export function carriedPermissionWord(rawModes, word) {
  const had = typeof word === 'string' ? word.trim() : ''
  if (!had) return null
  if ((rawModes ?? []).some((row) => rowWord(row) === had)) return had
  if (planBase(had)) return resolvePermissionWord(rawModes, had)
  return BY_ID.has(SAME_MODE[had] ?? had) ? resolvePermissionWord(rawModes, had) : null
}

/**
 * Human label for a permission word (or the harness's default permission when
 * unset), always translated into RMA's canonical names.
 */
export function permissionModeLabel(rawModes, word, defaultPermission = null) {
  const target = (typeof word === 'string' && word.trim())
    || (typeof defaultPermission === 'string' && defaultPermission.trim())
    || null
  if (!target) return 'App default'
  const items = permissionModeItems(rawModes)
  const exact = items.find((item) => item.id === target || item.wireWords.includes(target))
  if (exact) return exact.name
  if (rawModes?.some?.((row) => row?.native === true)) return target
  const base = planBase(target)
  if (base) return 'Plan · ' + (base === 'bypass_permissions' ? 'Bypass' : BY_ID.get(base).label)
  const canonical = canonicalPermissionId(target)
  if (canonical && BY_ID.has(canonical)) return BY_ID.get(canonical).label
  return target
}
