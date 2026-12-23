const HUNK = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/

/**
 * A unified diff as numbered lines: `{kind, old, new, text}` with kind
 * 'same', 'add', 'del', 'gap' (lines left out between two parts) or 'note'.
 * Hunk lengths decide where a part ends, so a changed line that itself starts
 * with '--' or '++' is never taken for a file header.
 */
export function parseDiff(diff) {
  const rows = []
  let left = 0
  let right = 0
  let oldLine = 0
  let newLine = 0
  for (const line of String(diff ?? '').split('\n')) {
    if (left <= 0 && right <= 0) {
      const hunk = line.match(HUNK)
      if (hunk) {
        oldLine = Number(hunk[1])
        newLine = Number(hunk[3])
        left = Number(hunk[2] ?? 1)
        right = Number(hunk[4] ?? 1)
        if (rows.length || oldLine > 1 || newLine > 1) rows.push({ kind: 'gap', old: null, new: null, text: '' })
      } else if (line.startsWith('\\') && rows.length) {
        rows.push({ kind: 'note', old: null, new: null, text: 'No line break at the end of the file' })
      }
      continue
    }
    const body = line.slice(1).replace(/\r$/, '')
    if (line[0] === '+') {
      rows.push({ kind: 'add', old: null, new: newLine++, text: body })
      right -= 1
    } else if (line[0] === '-') {
      rows.push({ kind: 'del', old: oldLine++, new: null, text: body })
      left -= 1
    } else if (line[0] === '\\') {
      rows.push({ kind: 'note', old: null, new: null, text: 'No line break at the end of the file' })
    } else {
      rows.push({ kind: 'same', old: oldLine++, new: newLine++, text: body })
      left -= 1
      right -= 1
    }
  }
  return rows
}
