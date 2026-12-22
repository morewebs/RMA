import assert from 'node:assert/strict'
import { readdirSync, readFileSync } from 'node:fs'
import test from 'node:test'
import { fakeContext, count } from '../fake-context.js'
import { BUILTIN_FILES, BUILTIN_NAMES } from './builtin/index.js'
import { createLooks } from './collection.js'
import { drawLook } from './draw.js'
import { compileFormula, parseLook } from './format.js'

const dot = (extra = {}) => ({ type: 'ellipse', x: 0, y: 0, w: 'R', h: 'R', fill: '#fff', ...extra })
const look = (extra = {}) => ({ id: 'a', name: 'A', shapes: [dot()], ...extra })

test('formulas keep precedence and know a few functions', () => {
  assert.equal(compileFormula('1+2*3-4/2')({}), 5)
  assert.equal(compileFormula('-(2+3)*2')({}), -10)
  assert.equal(compileFormula('max(1, pow(2,3), min(9, 4)) + floor(1.9) + round(0.5) + abs(-1) + sqrt(4)')({}), 13)
  assert.equal(compileFormula('head(0) + head(1)')({}), 1)
  assert.equal(compileFormula('R*2')({ R: 4 }), 8)
})

test('nothing reachable from an object is a variable or a function', () => {
  for (const name of ['constructor', '__proto__', 'toString']) {
    assert.throws(() => compileFormula(name)({}), /unknown variable/)
    assert.throws(() => compileFormula(`${name}(1)`), /unknown function/)
  }
  assert.throws(() => compileFormula(`${'1+'.repeat(100)}1`), /too long/)
  assert.throws(() => compileFormula('1;alert(1)'))
})

test('a file with anything wrong in it is refused whole', () => {
  assert.ok(parseLook(look()))
  assert.ok(parseLook(look({ shapes: Array(120).fill(dot()) })))
  for (const bad of [
    look({ shapes: Array(121).fill(dot()) }),
    look({ shapes: [{ type: 'repeat', count: 1, shapes: Array(120).fill(dot()) }] }),
    look({ shapes: [dot({ fill: 'red' })] }),
    look({ shapes: [dot({ fill: 'url(x)' })] }),
    look({ shapes: [{ type: 'star' }] }),
    look({ shapes: [{ type: 'constructor' }] }),
    look({ shapes: [{ type: 'poly', points: [[0, 0], [1, 1]] }] }),
    look({ shapes: [dot({ w: 'R*(' })] }),
    look({ id: 'a b' }),
    look({ name: '' }),
    look({ name: 'x'.repeat(41) }),
    look({ body: ['#fff', 'nope'] }),
    null,
  ]) assert.equal(parseLook(bad), null)
})

test('limits are clamped and names of the wrong length dropped', () => {
  assert.equal(parseLook(look({ lookRange: 9 })).lookRange, 1)
  assert.equal(parseLook(look({ lookRange: 0 })).lookRange, 0.1)
  assert.deepEqual(parseLook(look({ names: { it: 'Ciao', de: 'x'.repeat(41) } })).names, { it: 'Ciao' })
  const band = { type: 'band', x: 'u', top: 0, bottom: 1, steps: 500 }
  assert.equal(parseLook(look({ shapes: [band] })).shapes[0].steps, 48)
  assert.equal(parseLook(look({ shapes: [{ type: 'meridian', lon: 0, width: 1, steps: 1 }] })).shapes[0].steps, 4)
})

test('when at zero draws nothing, a tiny head is not dressed, repeats stop at 60', () => {
  const draw = (file, R = 20) => {
    const ctx = fakeContext()
    drawLook(ctx, parseLook(file), { R }, {}, 'front')
    return count(ctx, 'fill')
  }
  assert.equal(draw(look()), 1)
  assert.equal(draw(look({ shapes: [dot({ when: 'yaw' })] })), 0)
  assert.equal(draw(look(), 4), 0)
  assert.equal(draw(look({ shapes: [{ type: 'repeat', count: 500, shapes: [dot()] }] })), 60)
  assert.equal(draw(look({ shapes: [dot({ w: 'nope' })] })), 0)
})

test('the twenty built-in looks and every example parse, with their own ids', () => {
  assert.equal(BUILTIN_FILES.length, 20)
  const parsed = BUILTIN_FILES.map(parseLook)
  assert.ok(parsed.every(Boolean))
  assert.equal(new Set(parsed.map((l) => l.id)).size, 20)
  assert.deepEqual(parsed.map((l) => l.id), Object.keys(BUILTIN_NAMES))
  assert.ok(parsed.some((l) => l.kind === 'face') && parsed.some((l) => l.body))
  assert.ok(JSON.stringify(parsed).includes('physDx'))
  for (const l of parsed) {
    const ctx = fakeContext()
    for (const layer of ['behind', 'body', 'front']) drawLook(ctx, l, { R: 30, yaw: 0.3 }, {}, layer)
    assert.ok(count(ctx, 'fill') + count(ctx, 'stroke') >= l.shapes.length, l.id)
  }
  const dir = new URL('examples/', import.meta.url)
  const types = readdirSync(dir).map((name) => {
    const file = parseLook(JSON.parse(readFileSync(new URL(name, dir), 'utf8')))
    assert.ok(file, name)
    return file.shapes[0].type
  })
  assert.deepEqual(types.sort(), ['band', 'dome', 'ellipse', 'heart', 'meridian', 'poly', 'rect', 'repeat'])
})

test('an own file wins, the list is stable and listeners hear only of a new set', () => {
  const looks = createLooks([look({ id: 'z' }), look({ id: 'b' })])
  let told = 0
  looks.subscribe(() => told++)
  looks.setOwn([look({ id: 'd' }), look({ id: 'c' }), look({ id: 'b', name: 'Mine' })])
  assert.deepEqual(looks.ids(), ['z', 'b', 'c', 'd'])
  assert.equal(looks.find('b').name, 'Mine')
  looks.setOwn([look({ id: 'b' }), look({ id: 'c' }), look({ id: 'd' })])
  assert.equal(told, 1)
})
