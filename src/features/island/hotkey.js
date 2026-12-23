import { t } from '../../i18n/index.js'

/** A recorded combination in the shell's words, or null without Ctrl, Alt or Cmd. */
export function nativeKeys(combo, mac) {
  if (!combo) return null
  const parts = combo.split('+')
  if (!parts.some((part) => part === 'Mod' || part === 'Ctrl' || part === 'Alt')) return null
  return parts.map((part) => {
    if (part === 'Mod') return mac ? 'Super' : 'Control'
    return part === 'Ctrl' ? 'Control' : part
  }).join('+')
}

export const shownKeys = (keys) => keys.replace('Control', 'Ctrl')

export function statusWords(row) {
  return {
    'in-app': t('That key is already used inside RMA.'),
    reserved: t('The system keeps that key.'),
    invalid: t('That key cannot be used.'),
    duplicate: t('Another RMA shortcut uses that key.'),
    'os-refused': t('The system refused it, often because another app holds that key.'),
  }[row?.status] ?? ''
}
