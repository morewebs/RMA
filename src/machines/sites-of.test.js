import assert from 'node:assert/strict'
import test from 'node:test'
import { sitesOf } from './sites-of.js'

test('a program in a folder is that project\'s site', () => {
  assert.deepEqual(sitesOf([
    { port: 3000, program: 'node', folder: '/home/ada/shop-api' },
    { port: 5173, program: null, folder: 'C:\\work\\shop\\' },
  ]).sites, [
    { port: 3000, title: 'shop-api', about: 'Port 3000 · node' },
    { port: 5173, title: 'shop', about: 'Port 5173' },
  ])
})

test('other programs stand apart, and system services are left out', () => {
  const { sites, others } = sitesOf([
    { port: 22, program: null, folder: null },
    { port: 80, program: null, folder: null },
    { port: 5432, program: 'postgres', folder: null },
  ])
  assert.deepEqual(sites, [])
  assert.deepEqual(others.map(({ port, title }) => [port, title]), [[80, 'Port 80'], [5432, 'postgres']])
})
