import assert from 'node:assert/strict'
import test from 'node:test'
import { closest, crumbsOf, freeName, isInside, joinPath, nameOf, nameProblem, namesBelow, parentOf, samePath, shortPath, stemLength, typedPath } from './paths.js'

test('a path is joined and taken apart the way its own computer writes it', () => {
  assert.equal(joinPath('/srv/shop', 'src', 'a.ts'), '/srv/shop/src/a.ts')
  assert.equal(joinPath('/', 'srv'), '/srv')
  assert.equal(joinPath('C:\\', 'Users'), 'C:\\Users')
  assert.equal(joinPath('C:\\work', 'src/a.ts'), 'C:\\work\\src\\a.ts')
  assert.equal(joinPath('\\\\nas\\media', 'film'), '\\\\nas\\media\\film')
  assert.equal(nameOf('/srv/shop/'), 'shop')
  assert.equal(nameOf('/'), '/')
  assert.equal(nameOf('C:\\'), 'C:\\')
  assert.equal(parentOf('/srv'), '/')
  assert.equal(parentOf('/'), null)
  assert.equal(parentOf('C:\\work'), 'C:\\')
  assert.equal(parentOf('\\\\nas\\media'), null)
})

test('a backslash is part of a name outside Windows', () => {
  assert.equal(nameOf('/srv/a\\b'), 'a\\b')
  assert.equal(joinPath('/srv', 'a\\b'), '/srv/a\\b')
})

test('a folder holds only what is really below it', () => {
  assert.deepEqual(namesBelow('/srv/shop', '/srv/shop/src/a.ts'), ['src', 'a.ts'])
  assert.equal(isInside('/srv/shop', '/srv/shop-old/a.ts'), false)
  assert.equal(isInside('/srv/shop', '/srv'), false)
  assert.equal(samePath('/srv/shop', '/srv/shop/'), true)
  assert.equal(samePath('/srv/Shop', '/srv/shop'), false)
  assert.equal(samePath('C:\\Work', 'c:/work'), true)
})

test('the way to a folder starts at the closest base', () => {
  const bases = [{ name: 'Home', path: '/home/sam' }, { name: 'shop', path: '/home/sam/shop' }]
  assert.equal(closest(bases, '/home/sam/shop/src').name, 'shop')
  assert.equal(closest(bases, '/etc'), undefined)
  assert.deepEqual(crumbsOf('/home/sam/shop/src', bases).map(({ name, path }) => [name, path]), [['shop', '/home/sam/shop'], ['src', '/home/sam/shop/src']])
  assert.deepEqual(crumbsOf('/home/sam/notes', bases).map(({ name }) => name), ['Home', 'notes'])
  assert.deepEqual(crumbsOf('/etc/nginx', bases).map(({ path }) => path), ['/', '/etc', '/etc/nginx'])
  assert.deepEqual(crumbsOf('D:\\data\\in').map(({ path }) => path), ['D:\\', 'D:\\data', 'D:\\data\\in'])
  assert.equal(shortPath('/home/sam/shop', '/home/sam'), '~/shop')
  assert.equal(shortPath('/etc', '/home/sam'), '/etc')
})

test('a typed path is read from where the person is', () => {
  const at = '/srv/shop/src'
  assert.equal(typedPath('checkout', at), '/srv/shop/src/checkout')
  assert.equal(typedPath('../logs', at), '/srv/shop/logs')
  assert.equal(typedPath('../../../../..', at), '/')
  assert.equal(typedPath('~/notes', at, '/home/sam'), '/home/sam/notes')
  assert.equal(typedPath('~/notes', at), null)
  assert.equal(typedPath(' "/var/log" ', at), '/var/log')
  assert.equal(typedPath('D:/data', 'C:\\work'), 'D:\\data')
  assert.equal(typedPath('\\logs', 'C:\\work'), 'C:\\logs')
  assert.equal(typedPath('  ', at), null)
})

test('a name is refused before it is sent, by the rules of its computer', () => {
  assert.equal(nameProblem('a:b', '/srv'), null)
  assert.match(nameProblem('a:b', 'C:\\work'), /cannot have :/)
  assert.match(nameProblem('a/b', '/srv'), /cannot have \//)
  assert.match(nameProblem('a.', 'C:\\work'), /dot or a space/)
  assert.match(nameProblem(' ', '/srv'), /Type a name/)
  assert.match(nameProblem('..', '/srv'), /not a name/)
})

test('a copy gets the first free name, like the machine gives it', () => {
  assert.equal(freeName('a.txt', ['b.txt']), 'a.txt')
  assert.equal(freeName('a.txt', ['A.txt', 'a 2.txt']), 'a 3.txt')
  assert.equal(freeName('v1.2', ['v1.2'], true), 'v1.2 2')
  assert.equal(freeName('.env', ['.env']), '.env 2')
  assert.equal(stemLength('photo.tar.gz', false), 9)
})
