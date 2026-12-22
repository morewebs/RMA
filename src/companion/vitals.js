// What the computer's readings mean to the companion, and the line shown on
// hover. Pure. Nothing here reads the computer: that is the shell's work and is
// not built yet.
//
// Readings: { cpu: 0..1, processes: [names], thermal: 'fair'|'serious'|'critical',
// memory: 'warning'|'critical', battery: { percent, charging } }.

import { t } from '../i18n/index.js'
import { CALM } from './mood-layer.js'

export const BUSY_AT = 0.8
const HOT = { fair: 0.4, serious: 0.8, critical: 1 }
const FULL = { warning: 0.6, critical: 1 }

/** Busy only after two readings in a row at 80 % or more. */
export function moodFrom(readings, previous = null, streakTired = 0) {
  if (!readings) return { ...CALM, tired: streakTired }
  const { cpu = 0, thermal, memory, battery } = readings
  const loaded = cpu >= BUSY_AT && (previous?.cpu ?? 0) >= BUSY_AT
  const draining = battery != null && !battery.charging
  return {
    busy: loaded ? Math.min(1, (cpu - 0.6) / 0.3) : 0,
    hot: HOT[thermal] ?? 0,
    full: FULL[memory] ?? 0,
    tired: Math.max(draining && battery.percent < 20 ? 1 : 0, streakTired),
    asleep: draining && battery.percent < 10,
  }
}

const low = (battery) => battery != null && !battery.charging && battery.percent < 20

/** Plugged in while it was low: worth a happy moment. */
export const pluggedInWhileLow = (previous, next) => low(previous?.battery) && next?.battery?.charging === true

/** At most two parts, the most telling first; empty when there is nothing to say. */
export function describe(mood, readings) {
  const parts = []
  if (mood.busy > 0) {
    const names = (readings?.processes ?? []).slice(0, 2).join(', ')
    const load = t('CPU {percent} %', { percent: Math.round((readings?.cpu ?? 0) * 100) })
    parts.push(names ? `${load} · ${names}` : load)
  }
  if (mood.hot > 0) parts.push(mood.hot >= 0.8 ? t('Hot') : t('Warm'))
  if (mood.full > 0) parts.push(mood.full >= 1 ? t('Memory full') : t('Memory short'))
  if (low(readings?.battery)) parts.push(t('Battery {percent} %', { percent: readings.battery.percent }))
  return parts.slice(0, 2).join(' · ')
}

/** Which colour the dot before the line takes: hot, else busy, else full, else battery. */
export function dotKind(mood, readings) {
  if (mood.hot > 0) return 'hot'
  if (mood.busy > 0) return 'busy'
  if (mood.full > 0) return 'full'
  return low(readings?.battery) ? 'battery' : null
}
