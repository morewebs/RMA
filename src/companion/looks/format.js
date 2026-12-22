// A look is a JSON file: an id, a name, and shapes placed with short formulas
// around the companion's head. Formulas are a tiny arithmetic language parsed
// here, never eval, and every number, colour and count of a file is checked, so
// a broken or hostile file can at worst be refused.
//
// The file format and formula parser are adapted from MIT-licensed code, see
// THIRD-PARTY_NOTICES.md.

export const MAX_FORMULA = 200
export const MAX_SHAPES = 120
export const MAX_REPEAT = 60
const MAX_CACHE = 2000

const FUNCTIONS = {
  sin: Math.sin, cos: Math.cos, abs: Math.abs, floor: Math.floor, round: Math.round,
  min: Math.min, max: Math.max, sqrt: Math.sqrt, pow: Math.pow,
  // head(u): how high the ring reaches at a fraction u of its half width.
  head: (u = 0) => Math.sqrt(Math.max(0, 1 - Math.min(1, Math.abs(u)) ** 2)),
}

const compiled = new Map()

/** Arithmetic with + - * / ( ), numbers, variables and the functions above. */
export function compileFormula(source) {
  const cached = compiled.get(source)
  if (cached) return cached
  if (source.length > MAX_FORMULA) throw new Error('formula too long')
  const tokens = source.match(/\d+\.?\d*|\.\d+|[A-Za-z_]\w*|[-+*/(),]|\S/g) ?? []
  let pos = 0
  const peek = () => tokens[pos]
  const take = (want) => {
    const token = tokens[pos++]
    if (want !== undefined && token !== want) throw new Error(`expected ${want}`)
    return token
  }

  function expression() {
    let left = term()
    while (peek() === '+' || peek() === '-') {
      const op = take()
      const l = left
      const r = term()
      left = op === '+' ? (e) => l(e) + r(e) : (e) => l(e) - r(e)
    }
    return left
  }
  function term() {
    let left = unary()
    while (peek() === '*' || peek() === '/') {
      const op = take()
      const l = left
      const r = unary()
      left = op === '*' ? (e) => l(e) * r(e) : (e) => l(e) / r(e)
    }
    return left
  }
  function unary() {
    if (peek() !== '-') return primary()
    take()
    const inner = unary()
    return (e) => -inner(e)
  }
  function primary() {
    const token = take()
    if (token === undefined) throw new Error('unexpected end')
    if (token === '(') {
      const inner = expression()
      take(')')
      return inner
    }
    if (/^[\d.]/.test(token)) {
      const n = Number(token)
      if (!Number.isFinite(n)) throw new Error(`bad number ${token}`)
      return () => n
    }
    if (!/^[A-Za-z_]/.test(token)) throw new Error(`unexpected ${token}`)
    if (peek() !== '(') {
      return (env) => {
        // Own numbers only: `constructor` and the like live on every object.
        const value = Object.hasOwn(env, token) ? env[token] : undefined
        if (typeof value !== 'number') throw new Error(`unknown variable ${token}`)
        return value
      }
    }
    if (!Object.hasOwn(FUNCTIONS, token)) throw new Error(`unknown function ${token}`)
    const fn = FUNCTIONS[token]
    take('(')
    const args = []
    if (peek() !== ')') {
      args.push(expression())
      while (peek() === ',') {
        take()
        args.push(expression())
      }
    }
    take(')')
    return (e) => fn(...args.map((a) => a(e)))
  }

  const out = expression()
  if (pos < tokens.length) throw new Error(`unexpected ${tokens[pos]}`)
  if (compiled.size >= MAX_CACHE) compiled.clear()
  compiled.set(source, out)
  return out
}

/** A number or a formula in `env`; anything that is not finite is the fallback. */
export function num(value, env, fallback = 0) {
  if (value === undefined) return fallback
  const n = typeof value === 'number' ? value : compileFormula(value)(env)
  return Number.isFinite(n) ? n : fallback
}

const COLOR = /^(?:#[0-9a-f]{3,8}|rgba?\(\s*[\d.]+\s*(?:,\s*[\d.]+\s*){2,3}\))$/i
const ID = /^[A-Za-z0-9_-]{1,40}$/
const NAME = /^[A-Za-z_]\w*$/
const LAYERS = ['front', 'behind', 'body']

const isObject = (v) => v !== null && typeof v === 'object' && !Array.isArray(v)
const nameOk = (v) => typeof v === 'string' && v.length >= 1 && v.length <= 40

function formula(value, what) {
  if (typeof value === 'number' && Number.isFinite(value)) return value
  if (typeof value !== 'string' || value.length > MAX_FORMULA) throw new Error(`${what}: not a number or a formula`)
  compileFormula(value)
  return value
}

function colour(value, what) {
  if (typeof value !== 'string' || !COLOR.test(value)) throw new Error(`${what}: not a colour`)
  return value
}

function pair(value, what) {
  if (!Array.isArray(value) || value.length !== 2) throw new Error(`${what}: two values`)
  return [formula(value[0], what), formula(value[1], what)]
}

function fill(value) {
  if (typeof value === 'string') return colour(value, 'fill')
  if (!Array.isArray(value?.gradient) || value.gradient.length !== 2) throw new Error('fill: a colour or a gradient')
  return {
    gradient: [colour(value.gradient[0], 'gradient'), colour(value.gradient[1], 'gradient')],
    from: pair(value.from, 'gradient.from'),
    to: pair(value.to, 'gradient.to'),
  }
}

function variables(value, what) {
  return Object.entries(value ?? {}).map(([name, v]) => {
    if (!NAME.test(name)) throw new Error(`${what}: a name`)
    return [name, formula(v, `${what}.${name}`)]
  })
}

const FIELDS = { rect: ['x', 'y', 'w', 'h'], ellipse: ['x', 'y', 'w', 'h'], dome: ['cx', 'cy', 'r', 'base'], heart: ['x', 'y', 'size'], band: ['x', 'top', 'bottom'], meridian: ['lon', 'width'], poly: [] }
const STEP_MAX = { band: 48, meridian: 40 }

function shape(raw, seen) {
  if (++seen.count > MAX_SHAPES) throw new Error('too many shapes')
  if (!isObject(raw)) throw new Error('shape: an object')
  if (raw.type === 'repeat') {
    if (!Array.isArray(raw.shapes)) throw new Error('repeat: shapes')
    return {
      type: 'repeat',
      count: formula(raw.count, 'repeat.count'),
      every: typeof raw.every === 'number' && raw.every >= 1 ? Math.floor(raw.every) : undefined,
      as: typeof raw.as === 'string' && NAME.test(raw.as) ? raw.as : 'i',
      vars: variables(raw.vars, 'repeat.vars'),
      shapes: raw.shapes.map((s) => shape(s, seen)),
    }
  }
  if (!Object.hasOwn(FIELDS, raw.type)) throw new Error(`unknown shape ${String(raw.type)}`)
  const out = { type: raw.type }
  for (const key of FIELDS[raw.type]) out[key] = formula(raw[key], `${raw.type}.${key}`)
  for (const key of ['when', 'lineWidth']) if (raw[key] !== undefined) out[key] = formula(raw[key], key)
  if (raw.fill !== undefined) out.fill = fill(raw.fill)
  if (raw.stroke !== undefined) out.stroke = colour(raw.stroke, 'stroke')
  if (LAYERS.includes(raw.layer)) out.layer = raw.layer
  if (raw.follow === true) out.follow = true
  if (raw.clip === true) out.clip = true
  if (raw.type === 'rect' && raw.r !== undefined) out.r = formula(raw.r, 'rect.r')
  if (raw.type in STEP_MAX) {
    for (const key of ['from', 'to']) if (raw[key] !== undefined) out[key] = formula(raw[key], `${raw.type}.${key}`)
    if (typeof raw.steps === 'number') out.steps = Math.max(4, Math.min(STEP_MAX[raw.type], Math.floor(raw.steps)))
  }
  if (raw.type === 'poly') {
    if (!Array.isArray(raw.points) || raw.points.length < 3 || raw.points.length > 40) throw new Error('poly: 3 to 40 points')
    out.points = raw.points.map((p) => pair(p, 'poly'))
  }
  return out
}

/** A file's content as a look, or null when it is not a usable one. */
export function parseLook(raw) {
  try {
    if (!isObject(raw) || typeof raw.id !== 'string' || !ID.test(raw.id)) return null
    if (!nameOk(raw.name) || !Array.isArray(raw.shapes)) return null
    const seen = { count: 0 }
    const names = Object.fromEntries(Object.entries(raw.names ?? {}).filter(([, text]) => nameOk(text)))
    return {
      id: raw.id,
      name: raw.name,
      names,
      kind: raw.kind === 'face' ? 'face' : 'hat',
      layer: raw.layer === 'behind' ? 'behind' : 'front',
      body: Array.isArray(raw.body) && raw.body.length === 2 ? [colour(raw.body[0], 'body'), colour(raw.body[1], 'body')] : null,
      glow: raw.glow == null ? null : colour(raw.glow, 'glow'),
      lookRange: typeof raw.lookRange === 'number' && Number.isFinite(raw.lookRange) ? Math.min(1, Math.max(0.1, raw.lookRange)) : 1,
      vars: variables(raw.vars, 'vars'),
      shapes: raw.shapes.map((s) => shape(s, seen)),
    }
  } catch {
    return null
  }
}
