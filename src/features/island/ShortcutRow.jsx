// The one desktop-wide key: it opens the island and gives it the keyboard.

import { useEffect, useState } from 'react'
import { errorCopy } from '../../error-copy.js'
import { globalKeysReport, globalKeysSave, globalKeysSuspend } from '../../global-keys.js'
import { t } from '../../i18n/index.js'
import { comboFromEvent } from '../../shortcuts.js'
import { nativeKeys, shownKeys, statusWords } from './hotkey.js'

export const ACTION = 'island-toggle'
const mac = typeof navigator !== 'undefined' && /Mac/i.test(navigator.platform)

export default function ShortcutControl({ disabled, name }) {
  const [row, setRow] = useState(null)
  const [recording, setRecording] = useState(false)
  const [error, setError] = useState(null)
  const read = (report) => setRow(report?.actions?.find((a) => a.id === ACTION) ?? null)

  useEffect(() => {
    if (!disabled) globalKeysReport().then(read, (err) => setError(errorCopy(err)))
  }, [disabled])
  // The saved key would otherwise fire while a new one is pressed.
  useEffect(() => {
    if (!recording) return undefined
    globalKeysSuspend(true).catch(() => {})
    return () => { globalKeysSuspend(false).then(read, () => {}) }
  }, [recording])

  const save = async (keys) => {
    setError(null)
    try {
      read(await globalKeysSave(ACTION, keys, Boolean(keys)))
    } catch (err) {
      setError(errorCopy(err))
    }
  }
  const onKeyDown = (event) => {
    if (!recording || event.key === 'Tab') return
    event.preventDefault()
    event.stopPropagation()
    if (event.key === 'Escape') { setRecording(false); return }
    const keys = nativeKeys(comboFromEvent(event, mac), mac)
    if (!keys) return
    setRecording(false)
    save(keys)
  }
  const status = error ?? statusWords(row)

  return (
    <span className="isl-hotkey">
      <span className="isl-hotkey-buttons">
        <button type="button" className="pn-btn" disabled={disabled} aria-label={name}
          onClick={() => setRecording(!recording)} onKeyDown={onKeyDown} onBlur={() => setRecording(false)}>
          {recording ? t('Press the keys') : row?.keys ? shownKeys(row.keys) : t('Set shortcut')}
        </button>
        {row?.keys && !recording && (
          <button type="button" className="pn-btn" disabled={disabled} onClick={() => save(null)}>{t('Remove')}</button>
        )}
      </span>
      <span className="pn-detail" role="status">{status}</span>
    </span>
  )
}
