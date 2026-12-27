import { useState, useSyncExternalStore } from 'react'
import { CaretDown } from '@phosphor-icons/react'
import { formatDate, t } from '../../i18n/index.js'
import PickerMenu from '../../PickerMenu.jsx'
import Toggle from '../../Toggle.jsx'
import { useAnchoredPicker } from '../../use-anchored-picker.js'
import { KINDS } from './kinds.js'
import { notifyStore } from './notify.js'
import { quietTimes } from './prefs.js'
import { notices } from '../../phone/notices.js'
import { showSystem, systemAvailable } from './system.js'
import { errorCopy } from '../../error-copy.js'
import { useBuiltInOwned } from '../built-in-host.jsx'
import { isMobile } from '../../platform.js'
import { CueSwitch, SoundsSwitch } from '../sounds/Switches.jsx'
import { rows } from './settings.js'
import './notify.css'

const [cardsRow, systemRow, kindsRow, quietRow, fromRow, toRow] = rows
const listed = KINDS.filter((kind) => kind.listed)
const clock = (minutes) => formatDate(new Date(2000, 0, 1, Math.floor(minutes / 60), minutes % 60), { hour: '2-digit', minute: '2-digit' })

function Words({ row }) {
  return (
    <div>
      <div className="pn-name">{t(row.label)}</div>
      <div className="pn-detail">{t(row.detail)}</div>
    </div>
  )
}

// A switch shows what storage kept, and says so when it refused.
function useKept() {
  const prefs = useSyncExternalStore(notifyStore.subscribe, notifyStore.read, notifyStore.read)
  const [notice, setNotice] = useState('')
  return { prefs, notice, setNotice, kept: (saved) => setNotice(saved ? '' : t('This setting could not be saved.')) }
}

function NotifySettings() {
  const { prefs, notice, setNotice, kept } = useKept()
  const { kindShown } = useBuiltInOwned()

  const test = async () => {
    setNotice('')
    try {
      if (isMobile && !await notices.allow()) {
        await notices.openSettings()
        return
      }
      await showSystem({ key: 'test', title: t('This is what a notification looks like'), body: t('RMA sends one when it is not in front.') })
      setNotice(t('Sent. Nothing showed? Your system may be blocking RMA or have Do Not Disturb on.'))
    } catch (error) {
      setNotice(errorCopy(error))
    }
  }

  // One column per way of telling. The first row turns a whole column off.
  const columns = [
    {
      id: 'toast', name: t('Card'), on: prefs.cards,
      all: <span data-stg="notify-cards"><Toggle label={t(cardsRow.label)} checked={prefs.cards} onChange={() => kept(notifyStore.setCards(!prefs.cards))} /></span>,
    },
    systemAvailable && {
      id: 'os', name: isMobile ? t('Phone') : t('Desktop'), on: prefs.system,
      all: <span data-stg="notify-system"><Toggle label={t(systemRow.label)} checked={prefs.system} onChange={() => kept(notifyStore.setSystem(!prefs.system))} /></span>,
    },
    !isMobile && { id: 'sound', name: t('Sound'), all: <SoundsSwitch onKept={kept} /> },
  ].filter(Boolean)

  const cell = (kind, { id, name, on }) => {
    const label = `${t(kind.label)}: ${name}`
    if (id === 'sound') return kind.cue && <CueSwitch cue={kind.cue} label={label} onKept={kept} />
    return (
      <Toggle label={label} checked={prefs.kinds[kind.id][id]} disabled={!on}
        onChange={() => kept(notifyStore.setKind(kind.id, id, !prefs.kinds[kind.id][id]))} />
    )
  }

  return (
    <div className="ntf">
      <div className="pn-list pn-list--tight">
        <div className="pn-row pn-row--stack" data-stg="notify-kinds">
          <table className="ntf-kinds">
            <thead>
              <tr>
                <th scope="col">{t(kindsRow.label)}</th>
                {columns.map(({ id, name }) => <th scope="col" key={id}>{name}</th>)}
              </tr>
            </thead>
            <tbody>
              <tr className="ntf-all">
                <th scope="row">{t('Everything')}</th>
                {columns.map(({ id, all }) => <td key={id}>{all}</td>)}
              </tr>
              {listed.filter((kind) => kindShown(kind.id)).map((kind) => (
                <tr key={kind.id}>
                  <th scope="row">{t(kind.label)}</th>
                  {columns.map((column) => <td key={column.id}>{cell(kind, column)}</td>)}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        {systemAvailable && (
          <div className="pn-row">
            <div>
              <div className="pn-name">{isMobile ? t('Try a notification') : t('Try a desktop notification')}</div>
              <div className="pn-detail">{isMobile
                ? t('Android shows these when RMA is not in front, and the progress of a chat you opened here.')
                : t('Your system shows these when RMA is not in front.')}</div>
            </div>
            <button type="button" className="pn-btn" disabled={!prefs.system} onClick={test}>{t('Send a test')}</button>
          </div>
        )}
      </div>
      <div className="pn-detail ntf-status" role="status">{notice}</div>
    </div>
  )
}

function QuietSettings() {
  const { prefs, notice, kept } = useKept()
  const menus = useAnchoredPicker('notify-quiet')

  const time = (row, edge) => (
    <>
      <button type="button" className="pn-btn ntf-time" aria-label={`${t(row.label)}: ${clock(prefs.quiet[edge])}`} {...menus.trigger(edge)}>
        {clock(prefs.quiet[edge])}
        <CaretDown aria-hidden="true" />
      </button>
      {menus.isOpen(edge) && (
        <PickerMenu
          label={t(row.label)}
          hideSearch
          compact
          items={quietTimes().map((minutes) => ({ id: String(minutes), name: clock(minutes) }))}
          groups={null}
          selectedId={String(prefs.quiet[edge])}
          onChoose={(id) => {
            kept(notifyStore.setQuiet({ [edge]: Number(id) }))
            menus.close()
          }}
          {...menus.menu}
        />
      )}
    </>
  )

  return (
    <div className="ntf">
      <div className="pn-list pn-list--tight">
        <div className="pn-row" data-stg="notify-quiet-on">
          <Words row={quietRow} />
          <Toggle label={t(quietRow.label)} checked={prefs.quiet.on} onChange={() => kept(notifyStore.setQuiet({ on: !prefs.quiet.on }))} />
        </div>
        <div className="pn-row">
          <div>
            <div className="pn-name">{t('Quiet between')}</div>
            <div className="pn-detail">{t('Every day, in this device’s time.')}</div>
          </div>
          <div className="ntf-times">
            <span data-stg="notify-quiet-from">{time(fromRow, 'from')}</span>
            <span className="pn-detail">{t('and')}</span>
            <span data-stg="notify-quiet-to">{time(toRow, 'to')}</span>
          </div>
        </div>
      </div>
      <div className="pn-detail ntf-status" role="status">{notice}</div>
    </div>
  )
}

export default { notify: NotifySettings, 'notify-quiet': QuietSettings }
