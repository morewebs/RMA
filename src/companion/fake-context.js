// A 2D context that records what was asked of it, for the drawing tests.

export function fakeContext() {
  const calls = []
  const state = { globalAlpha: 1 }
  const gradient = { addColorStop: () => {} }
  const ctx = new Proxy(state, {
    get(target, name) {
      if (name === 'calls') return calls
      if (name in target) return target[name]
      return (...args) => {
        calls.push({ name, args, fill: target.fillStyle, stroke: target.strokeStyle, font: target.font })
        return name.startsWith('create') ? gradient : undefined
      }
    },
    set(target, name, value) {
      target[name] = value
      return true
    },
  })
  return ctx
}

export const count = (ctx, name) => ctx.calls.filter((c) => c.name === name).length
