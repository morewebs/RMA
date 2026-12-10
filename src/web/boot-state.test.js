import assert from 'node:assert/strict'
import test from 'node:test'
import { resolveWebBootState, SLOW_BOOT_MS } from './boot-state.js'

test('unified console boot stays workspace-first instead of naming a single device', () => {
  const booting = resolveWebBootState({ phase: 'booting', machineName: 'ThinkPad-X1' })
  assert.equal(booting.screen, true)
  assert.equal(booting.ready, false)
  assert.equal(booting.tone, 'loading')
  assert.equal(booting.deviceScoped, false)
  assert.equal(booting.heading, 'Opening RMA')
  assert.equal(booting.machineName, null)
  assert.equal(booting.slowNote, 'Taking longer than usual?')

  const loadingShell = resolveWebBootState({
    phase: 'shell',
    machineId: 'm1',
    machineName: 'ThinkPad-X1',
    devicesAnswered: true,
    machineLoading: true,
    sessionsAnswered: false,
    projectsAnswered: false,
  })
  assert.equal(loadingShell.screen, true)
  assert.equal(loadingShell.heading, 'Opening RMA')
  assert.equal(loadingShell.machineName, null)
  assert.equal(loadingShell.canContinue, false)

  const slowShell = resolveWebBootState({
    phase: 'shell',
    machineId: 'm1',
    machineName: 'ThinkPad-X1',
    devicesAnswered: false,
    machineLoading: true,
    sessionsAnswered: false,
    slow: true,
  })
  assert.equal(slowShell.screen, true)
  assert.equal(slowShell.slow, true)
  assert.equal(slowShell.canContinue, true)
  assert.equal(slowShell.slowNote, 'Taking longer than usual?')

  const ready = resolveWebBootState({
    phase: 'shell',
    machineId: 'm1',
    machineName: 'ThinkPad-X1',
    devicesAnswered: true,
    capabilities: { harnesses: [] },
    machineLoading: false,
    sessionsAnswered: true,
    projectsAnswered: true,
  })
  assert.equal(ready.screen, false)
  assert.equal(ready.ready, true)
  assert.equal(ready.tone, 'ready')
})

test('unified console still opens when a single machine cannot be reached', () => {
  const entered = resolveWebBootState({
    phase: 'shell',
    machineId: 'm1',
    machineName: 'Office Mac',
    devicesAnswered: true,
    machineLoading: false,
    machineError: 'This computer could not be reached.',
    sessionsAnswered: true,
    projectsAnswered: false,
  })
  assert.equal(entered.screen, false)
  assert.equal(entered.ready, true)
})

test('workspace opens when its connection is ready, without waiting for projects or chat history', () => {
  const connection = {
    machineId: 'm1',
    devicesAnswered: true,
    capabilities: { harnesses: [] },
    machineLoading: false,
    sessionsAnswered: false,
    projectsAnswered: false,
  }
  for (const scope of [{}, { paired: true }, { pinnedMachine: true }]) {
    const state = resolveWebBootState({ ...connection, ...scope })
    assert.equal(state.ready, true)
    assert.equal(state.screen, false)
  }
})

test('unified console shows an error only when the account connection itself fails', () => {
  const accountErr = resolveWebBootState({
    phase: 'shell',
    devicesAnswered: false,
    connection: { state: 'error', error: 'Your account could not be reached.' },
  })
  assert.equal(accountErr.screen, true)
  assert.equal(accountErr.tone, 'error')
  assert.equal(accountErr.errorKind, 'account')
  assert.equal(accountErr.heading, 'Could not connect to RMA')
  assert.equal(accountErr.detail, 'Your account could not be reached.')
})

test('per-device connections (paired or pinned) keep device-specific heading and failure panel', () => {
  const pairedLoading = resolveWebBootState({
    phase: 'shell',
    paired: true,
    machineId: 'm1',
    machineName: '  Office Mac  ',
    devicesAnswered: true,
    machineLoading: true,
    sessionsAnswered: false,
  })
  assert.equal(pairedLoading.screen, true)
  assert.equal(pairedLoading.deviceScoped, true)
  assert.equal(pairedLoading.heading, 'Connecting to')
  assert.equal(pairedLoading.machineName, 'Office Mac')
  assert.equal(pairedLoading.slowNote, 'Taking longer than usual? Your computer may be waking up.')

  const pairedErr = resolveWebBootState({
    phase: 'shell',
    paired: true,
    machineId: 'm1',
    machineName: 'Office Mac',
    devicesAnswered: true,
    machineLoading: false,
    machineError: 'This computer could not be reached.',
  })
  assert.equal(pairedErr.screen, true)
  assert.equal(pairedErr.tone, 'error')
  assert.equal(pairedErr.errorKind, 'machine')
  assert.equal(pairedErr.heading, 'Could not reach')
  assert.equal(pairedErr.machineName, 'Office Mac')

  const pinnedErr = resolveWebBootState({
    phase: 'shell',
    pinnedMachine: true,
    machineId: 'm1',
    machineName: 'Lab Box',
    devicesAnswered: true,
    machineLoading: false,
    machineError: 'Timed out.',
  })
  assert.equal(pinnedErr.screen, true)
  assert.equal(pinnedErr.tone, 'error')
  assert.equal(pinnedErr.errorKind, 'machine')
  assert.equal(pinnedErr.machineName, 'Lab Box')
})

test('a selected machine without capabilities yet does not prematurely flash the shell before machineLoading flips', () => {
  const preEffect = resolveWebBootState({
    phase: 'shell',
    machineId: 'm1',
    devicesAnswered: true,
    machineLoading: false,
    capabilities: null,
    sessionsAnswered: true,
    projectsAnswered: true,
  })
  assert.equal(preEffect.screen, true)
  assert.equal(preEffect.ready, false)
})

test('everReady latches the workspace open across later machine switches and errors', () => {
  const switching = resolveWebBootState({
    phase: 'shell',
    everReady: true,
    machineId: 'm2',
    machineLoading: true,
    machineError: 'Temporary failure',
    sessionsAnswered: false,
  })
  assert.equal(switching.screen, false)
  assert.equal(switching.ready, true)
})

test('summary poll failure does not trap the user on boot once devices and machine settle', () => {
  const recovered = resolveWebBootState({
    phase: 'shell',
    machineId: 'm1',
    devicesAnswered: true,
    capabilities: { harnesses: [] },
    machineLoading: false,
    projectsAnswered: true,
    sessionsAnswered: false,
    summariesError: 'Your computers could not be reached.',
  })
  assert.equal(recovered.screen, false)
  assert.equal(recovered.ready, true)
})

test('accounts with zero machines settle cleanly once the device list answers', () => {
  const pending = resolveWebBootState({
    phase: 'shell',
    machineId: null,
    devicesAnswered: false,
  })
  assert.equal(pending.screen, true)
  assert.equal(pending.heading, 'Opening RMA')

  const emptyReady = resolveWebBootState({
    phase: 'shell',
    machineId: null,
    devicesAnswered: true,
    sessionsAnswered: false,
  })
  assert.equal(emptyReady.screen, false)
  assert.equal(emptyReady.ready, true)
})

test('SLOW_BOOT_MS stays in a sensible window before showing escape actions', () => {
  assert.ok(SLOW_BOOT_MS >= 4000 && SLOW_BOOT_MS <= 10000)
})
