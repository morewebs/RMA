// Two characters for each computer, for a chat's row that has no room for its
// name: "Studio server" is SS, "vps-1" and "vps-2" are V1 and V2. The row's
// tooltip and the filter say the name.

const own = (name) => {
  const words = String(name ?? '').split(/[^\p{L}\p{N}]+/u).filter(Boolean)
  const first = Array.from(words[0] ?? '?')
  return (words.length > 1 ? first[0] + Array.from(words.at(-1))[0] : first.slice(0, 2).join('')).toUpperCase()
}

/** `machines` is [{ id, name }]. Two that would read the same get a number each. */
export function machineMarks(machines) {
  const list = [...machines].sort((a, b) => String(a.name).localeCompare(String(b.name)) || (a.id < b.id ? -1 : 1))
  const count = new Map()
  for (const { name } of list) count.set(own(name), (count.get(own(name)) ?? 0) + 1)
  const used = new Set([...count].filter(([, n]) => n === 1).map(([mark]) => mark))
  const marks = new Map()
  for (const { id, name } of list) {
    let mark = own(name)
    for (let n = 1; count.get(own(name)) > 1 && (mark === own(name) || used.has(mark)); n += 1) mark = Array.from(own(name))[0] + n
    used.add(mark)
    marks.set(id, mark)
  }
  return marks
}
