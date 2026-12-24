import { useEffect, useId, useState } from 'react'
import { CaretDown } from '@phosphor-icons/react'
import BotFace from '../../BotFace.jsx'
import { HarnessMark } from '../../brand-marks.jsx'
import { errorCopy } from '../../error-copy.js'
import { N_, t } from '../../i18n/index.js'
import PickerMenu from '../../PickerMenu.jsx'
import { useConsole } from '../../state/console.jsx'
import { useAnchoredPicker } from '../../use-anchored-picker.js'
import { harnessLabel, harnessName } from '../../harness-names.js'
import Toggle from '../../Toggle.jsx'
import { SettingsFold } from '../../settings-controls.jsx'
import { clampAutoFold, clampFoldAway } from './geometry.js'
import ShortcutControl from './ShortcutRow.jsx'
import Swatch from './Swatch.jsx'
import { shownDisplay } from './displays.js'
import { slotColour, withSlotColour } from './colours.js'
import { MAX_SLOTS, chooseMainApp, sanitizeSlots, toggleSlot } from './slots.js'
import { DEFAULT_PREFS, listDisplays, readPrefs, savePrefs, settingsAvailable } from './island-ipc.js'
import { rows } from './settings.js'
import './island-settings.css'

const byKey = Object.fromEntries(rows.map((row) => [row.key, row]))
const [onRow, hoverRow, foldAwayRow, autoFoldRow, foldedRow, clockRow, displayRow] = rows
const {
  'island-position': positionRow, 'island-click': clickRow, 'island-shortcut': shortcutRow, 'island-main': mainRow,
  'island-usage-open': usageOpenRow, 'island-usage-compact': usageCompactRow, 'island-slots': slotsRow,
  'island-new-shortcut': newShortcutRow, 'island-outside': outsideRow, 'island-usage-tray': usageTrayRow,
} = byKey

// What's playing is stored but not offered: nothing in RMA knows it yet.
const foldedChoices = () => [
  { id: 'companion', name: t('Companion') },
  { id: 'time', name: t('Time') },
  { id: 'datetime', name: t('Date and time') },
  { id: 'usage', name: t('App usage') },
  { id: 'empty', name: t('Empty shape') },
  { id: 'nothing', name: t('Nothing') },
]

const positionChoices = () => [
  { id: 'top', name: t('Top centre') },
  { id: 'top-left', name: t('Top left') },
  { id: 'top-right', name: t('Top right') },
  { id: 'bottom-left', name: t('Bottom left') },
  { id: 'bottom-right', name: t('Bottom right') },
]

function Words({ row, htmlFor, detailId }) {
  const Name = htmlFor ? 'label' : 'div'
  return (
    <div>
      <Name className="pn-name" htmlFor={htmlFor}>{t(row.label)}</Name>
      <div className="pn-detail" id={detailId}>{t(row.detail)}</div>
    </div>
  )
}

// Kept as typed until the field is left or Enter is pressed, then held to range.
function NumberRow({ row, value, clamp, min, max, disabled, onSave }) {
  const id = useId()
  const [draft, setDraft] = useState(null)
  const commit = () => {
    if (draft === null) return
    const next = clamp(draft)
    setDraft(null)
    if (next !== value) onSave(next)
  }
  return (
    <>
      <Words row={row} htmlFor={id} detailId={`${id}-detail`} />
      <input id={id} className="isl-number" type="number" min={min} max={max} step={1}
        aria-describedby={`${id}-detail`} disabled={disabled} value={draft ?? value}
        onChange={(event) => setDraft(event.currentTarget.value)} onBlur={commit}
        onKeyDown={(event) => { if (event.key === 'Enter') commit() }} />
    </>
  )
}

function Picker({ row, items, selected, shown, disabled, onChoose }) {
  const menus = useAnchoredPicker('island')
  const current = shown ?? items.find((item) => item.id === selected)?.name ?? selected
  return (
    <>
      <Words row={row} />
      <button type="button" className="pn-btn isl-pick" disabled={disabled}
        aria-label={`${t(row.label)}: ${current}`} {...menus.trigger(row.key)}>
        <span>{current}</span>
        <CaretDown aria-hidden="true" />
      </button>
      {menus.isOpen(row.key) && (
        <PickerMenu label={t(row.label)} hideSearch compact items={items} groups={null} selectedId={selected}
          onChoose={(id) => { onChoose(id); menus.close() }} {...menus.menu} />
      )}
    </>
  )
}

/** The Apps this Machine has and the Bots that run here, as slots offer them. */
function useCatalog() {
  const { api, capabilities } = useConsole()
  const [bots, setBots] = useState(null)
  useEffect(() => {
    if (!api?.ready) return undefined
    let gone = false
    api.call('GET', '/bots').then((res) => {
      const list = Array.isArray(res?.bots) ? res.bots : Array.isArray(res) ? res : []
      if (!gone) setBots(list.map((bot) => bot.config ?? bot))
    }, () => {})
    return () => { gone = true }
  }, [api])
  const apps = (capabilities?.harnesses ?? []).filter((h) => h.enabled !== false).map((h) => ({
    id: `app:${h.id}`,
    app: h.id,
    name: harnessLabel(h),
    hint: h.available ? '' : t('Not connected'),
  }))
  const entries = [...apps, ...(bots ?? []).map((bot) => ({ id: `bot:${bot.id}`, bot, name: bot.name, hint: t('Bot') }))]
  // Until both lists are read, nothing is taken for gone.
  return { entries, complete: Boolean(bots) && apps.length > 0 }
}

function SlotSettings({ prefs, disabled, save }) {
  const { entries: catalog, complete } = useCatalog()
  const current = sanitizeSlots(prefs, complete ? (id) => catalog.some((entry) => entry.id === id) : undefined)
  const full = current.slots.length >= MAX_SLOTS
  const apps = catalog.filter((entry) => entry.app).map((entry) => ({ id: entry.id, name: entry.name }))
  return (
    <SettingsFold title={t(slotsRow.label)} data-stg="island-slots"
      detail={t('{used} of {max} slots in use', { used: current.slots.length, max: MAX_SLOTS })}>
        <div className="pn-row" data-stg="island-main">
          <Picker row={mainRow} items={apps} selected={current.mainApp} disabled={disabled}
            shown={apps.some((app) => app.id === current.mainApp) ? undefined : harnessName(current.mainApp.slice(4))}
            onChoose={(id) => {
              const next = chooseMainApp(current, id)
              if (next) save(next)
            }} />
        </div>
        <p className="stg-group-note isl-slots-note">{t(slotsRow.detail)}</p>
        {catalog.map((entry) => {
          const main = entry.id === current.mainApp
          const on = main || current.slots.includes(entry.id)
          const blocked = !on && full
          return (
            <div className="pn-row isl-slot-row" key={entry.id}>
              <Swatch name={entry.name} disabled={disabled} changed={Boolean(prefs.slotColours?.[entry.id])}
                colour={slotColour(entry.id, prefs.slotColours, entry.bot?.avatar)}
                onChoose={(value) => save({ slotColours: withSlotColour(prefs.slotColours, entry.id, value, entry.bot?.avatar) })} />
              <span className="isl-slot-mark" aria-hidden="true">
                {entry.app ? <HarnessMark harness={entry.app} /> : <BotFace botId={entry.bot.id} avatar={entry.bot.avatar} />}
              </span>
              <span className="pn-name pv">{entry.name}</span>
              <span className="pn-detail">{main ? t('Main App') : entry.hint}</span>
              <Toggle label={entry.name} checked={on} disabled={disabled || main || blocked}
                title={blocked ? t('All four slots are in use') : undefined}
                onChange={() => {
                  const slots = toggleSlot(current, entry.id)
                  if (slots) save({ slots })
                }} />
            </div>
          )
        })}
    </SettingsFold>
  )
}

// The Apps whose limits the daemon reports; the two that always can, until it answers.
function useUsageApps() {
  const { api } = useConsole()
  const [apps, setApps] = useState(['claude', 'codex'])
  useEffect(() => {
    if (!api?.ready) return undefined
    let gone = false
    api.call('GET', '/app-usage').then((res) => {
      const found = (res?.accounts ?? []).map((account) => account.app)
      if (!gone) setApps((known) => [...new Set([...known, ...found])])
    }, () => {})
    return () => { gone = true }
  }, [api])
  return apps
}

function UsageSettings({ prefs, disabled, pending, save }) {
  const apps = useUsageApps()
  const items = apps.map((app) => ({ id: app, name: harnessName(app) }))
  return (
    <SettingsFold title={t('App usage')} detail={t('What each App has left, in the island and the tray menu.')}>
      <div className="pn-row isl-usage-row" data-stg="island-usage-open">
        <Words row={usageOpenRow} />
        <div className="isl-usage-apps">
          {items.map((item) => (
            <span key={item.id}>
              {item.name}
              <Toggle label={`${t(usageOpenRow.label)}: ${item.name}`} checked={prefs.usageOpen.includes(item.id)}
                disabled={disabled} pending={pending}
                onChange={() => save({
                  usageOpen: apps.filter((app) => (app === item.id) !== prefs.usageOpen.includes(app)),
                })} />
            </span>
          ))}
        </div>
      </div>
      <div className="pn-row" data-stg="island-usage-compact">
        <Words row={usageCompactRow} />
        <Toggle label={t(usageCompactRow.label)} checked={prefs.usageCompact} disabled={disabled} pending={pending}
          onChange={() => save({ usageCompact: !prefs.usageCompact })} />
      </div>
      <div className="pn-row" data-stg="island-usage-tray">
        <Words row={usageTrayRow} />
        <Toggle label={t(usageTrayRow.label)} checked={prefs.usageTray} disabled={disabled} pending={pending}
          onChange={() => save({ usageTray: !prefs.usageTray })} />
      </div>
      <div className="pn-row" data-stg="island-usage-compact">
        <Picker row={{ key: 'island-usage-app', label: N_('Gauge and folded line show'), detail: N_('The App the compact gauge and the folded App usage line speak for.') }}
          items={items} selected={prefs.usageApp} disabled={disabled} onChoose={(usageApp) => save({ usageApp })} />
      </div>
    </SettingsFold>
  )
}

// The same consent as Settings > Apps gives, for this computer's own Claude
// Code and Codex together. A named account is switched there.
function OutsideRow({ disabled }) {
  const { api } = useConsole()
  const [sources, setSources] = useState(null)
  const [pending, setPending] = useState(false)
  const [error, setError] = useState(null)
  const mine = (sources ?? []).filter((source) => !source.label && source.supported !== false)
  const on = mine.length > 0 && mine.every((source) => source.enabled)
  const read = async () => setSources((await api.nativeChats({ limit: 1 }))?.sources ?? [])

  useEffect(() => {
    if (!api?.ready) return
    read().catch(() => {})
  }, [api])

  const change = async () => {
    setPending(true)
    setError(null)
    try {
      await api.configureNativeChats(mine.map((source) => source.id), !on)
      await read()
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setPending(false)
    }
  }
  return (
    <div className="pn-row" data-stg="island-outside">
      <div>
        <Words row={outsideRow} />
        {error && <div className="pn-detail" role="alert">{error}</div>}
      </div>
      <Toggle label={t(outsideRow.label)} checked={on} disabled={disabled || !mine.length} pending={pending} onChange={change} />
    </div>
  )
}

function IslandSettings() {
  const [prefs, setPrefs] = useState(null)
  const [error, setError] = useState(null)
  const [pending, setPending] = useState(false)

  useEffect(() => {
    if (!settingsAvailable) return undefined
    let gone = false
    readPrefs().then((value) => { if (!gone) setPrefs(value) }, (err) => { if (!gone) setError(errorCopy(err)) })
    return () => { gone = true }
  }, [])

  const save = async (patch) => {
    setPending(true)
    setError(null)
    try {
      setPrefs(await savePrefs(patch))
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setPending(false)
    }
  }

  // Read again after a choice, so the one it points at is marked.
  const [displays, setDisplays] = useState(null)
  useEffect(() => {
    if (!settingsAvailable) return undefined
    let gone = false
    listDisplays().then((list) => { if (!gone) setDisplays(list) }, () => {})
    return () => { gone = true }
  }, [prefs?.display])

  const shown = prefs ?? DEFAULT_PREFS
  const off = !prefs
  const displayItems = [
    { id: 'primary', name: t('Main display') },
    { id: 'cursor', name: t('Display under the pointer') },
    ...(displays ?? []).map((d) => ({ id: d.key, name: d.label })),
  ]
  const display = shownDisplay(shown.display, displays)
  const toggle = (row, key) => (
    <>
      <Words row={row} />
      <Toggle label={t(row.label)} checked={shown[key]} disabled={off} pending={pending}
        onChange={() => save({ [key]: !shown[key] })} />
    </>
  )

  return (
    <>
      <div className="pn-list pn-list--tight">
        <div className="pn-row" data-stg="island-on">{toggle(onRow, 'enabled')}</div>
        <div className="pn-row" data-stg="island-position">
          <Picker row={positionRow} items={positionChoices()} selected={shown.position} disabled={off}
            onChoose={(position) => save({ position })} />
        </div>
        <div className="pn-row" data-stg="island-display">
          <Picker row={displayRow} items={displayItems} selected={display.id} disabled={off}
            shown={display.gone ? t('Saved display (not connected)') : undefined}
            onChoose={(display) => save({ display })} />
        </div>
        <SlotSettings prefs={shown} disabled={off} save={save} />
        <SettingsFold title={t('Opening and folding')} detail={t('Hover, clicks, and what the folded island shows.')}>
          <div className="pn-row" data-stg="island-hover">{toggle(hoverRow, 'openOnHover')}</div>
          <div className="pn-row" data-stg="island-click">{toggle(clickRow, 'clickOpens')}</div>
          <div className="pn-row" data-stg="island-folded">
            <Picker row={foldedRow} items={foldedChoices()} selected={shown.foldedStyle} disabled={off}
              onChoose={(foldedStyle) => save({ foldedStyle })} />
          </div>
          <div className="pn-row" data-stg="island-clock">{toggle(clockRow, 'compactClock')}</div>
          <div className="pn-row" data-stg="island-fold-away">
            <NumberRow row={foldAwayRow} value={shown.foldAwayMinutes} clamp={clampFoldAway} min={1} max={1440}
              disabled={off} onSave={(foldAwayMinutes) => save({ foldAwayMinutes })} />
          </div>
          <div className="pn-row" data-stg="island-auto-fold">
            <NumberRow row={autoFoldRow} value={shown.autoFoldSeconds} clamp={clampAutoFold} min={5} max={120}
              disabled={off} onSave={(autoFoldSeconds) => save({ autoFoldSeconds })} />
          </div>
        </SettingsFold>
        <SettingsFold title={t('Shortcuts and outside chats')} detail={t('Keys that work from any app, and chats from a terminal.')}>
          <div className="pn-row" data-stg="island-shortcut">
            <Words row={shortcutRow} />
            <ShortcutControl action="island-toggle" disabled={off} name={t(shortcutRow.label)} />
          </div>
          <div className="pn-row" data-stg="island-new-shortcut">
            <Words row={newShortcutRow} />
            <ShortcutControl action="island-new" disabled={off} name={t(newShortcutRow.label)} />
          </div>
          <OutsideRow disabled={off} />
        </SettingsFold>
        <UsageSettings prefs={shown} disabled={off} pending={pending} save={save} />
      </div>
      <div className="pn-detail isl-settings-note" role="status">
        {error ?? (settingsAvailable ? '' : t('The island is available in the desktop app.'))}
      </div>
    </>
  )
}

export default { island: IslandSettings }
