// What is chosen in a list, by name. `at` is where the keyboard is, and `from`
// where a range began.

export const NOTHING = Object.freeze({ names: Object.freeze([]), at: null, from: null })

const between = (order, a, b) => {
  const [i, j] = [order.indexOf(a), order.indexOf(b)].sort((x, y) => x - y)
  return i < 0 ? [b] : order.slice(i, j + 1)
}

export const only = (name) => ({ names: [name], at: name, from: name })
export const moveTo = (selection, name) => ({ ...selection, at: name })
export const all = (order, selection) => ({ names: [...order], at: selection.at ?? order[0] ?? null, from: order[0] ?? null })

export function toggle(selection, name) {
  const has = selection.names.includes(name)
  return { names: has ? selection.names.filter((each) => each !== name) : [...selection.names, name], at: name, from: name }
}

export function extend(selection, order, name) {
  const from = selection.from !== null && order.includes(selection.from) ? selection.from : selection.at ?? name
  return { names: between(order, from, name), at: name, from }
}

/** The row a key leads to, or null when the key is not one of these. */
export function rowForKey(key, order, at, page = 10, across = 1) {
  if (!order.length) return null
  const i = order.indexOf(at)
  const steps = { ArrowDown: across, ArrowUp: -across, PageDown: page, PageUp: -page, ...(across > 1 ? { ArrowRight: 1, ArrowLeft: -1 } : {}) }
  if (key === 'Home') return order[0]
  if (key === 'End') return order.at(-1)
  if (!(key in steps)) return null
  if (i < 0) return steps[key] > 0 ? order[0] : order.at(-1)
  return order[Math.max(0, Math.min(order.length - 1, i + steps[key]))]
}

/** What is left of a choice when the folder changed. */
export function settle(selection, order) {
  const here = new Set(order)
  if (selection.names.every((name) => here.has(name)) && (selection.at === null || here.has(selection.at))) return selection
  return {
    names: selection.names.filter((name) => here.has(name)),
    at: here.has(selection.at) ? selection.at : null,
    from: here.has(selection.from) ? selection.from : null,
  }
}
