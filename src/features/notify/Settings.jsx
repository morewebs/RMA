import { useState, useSyncExternalStore } from 'react'
import { CaretDown } from '@phosphor-icons/react'
import { formatDate, t } from '../../i18n/index.js'
import PickerMenu from '../../PickerMenu.jsx'
import Toggle from '../../Toggle.jsx'
import { useAnchoredPicker } from '../../use-anchored-picker.js'
import { soundsAvailable } from '../sounds/sounds.js'
import { KINDS } from './kinds.js'
import { notifyStore } from './notify.js'
import { quietTimes } from './prefs.js'
import { rows } from './settings.js'
import './notify.css'

const [cardsRow, kindsRow, quietRow, fromRow, toRow] = rows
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
  return { prefs, notice, kept: (saved) => setNotice(saved ? '' : t('This setting could not be saved.')) }
}

function NotifySettings() {
  const { prefs, notice, kept } = useKept()

  const channel = (kind, name, label) => (
    <span className="ntf-choice">
      <span aria-hidden="true">{label}</span>
      <Toggle label={`${t(kind.label)}: ${label}`} checked={prefs.kinds[kind.id][name]}
        onChange={() => kept(notifyStore.setKind(kind.id, name, !prefs.kinds[kind.id][name]))} />
    </span>
  )

  return (
    <div className="ntf">
      <div className="pn-list pn-list--tight">
        <div className="pn-row" data-stg="notify-cards">
          <Words row={cardsRow} />
          <Toggle label={t(cardsRow.label)} checked={prefs.cards} onChange={() => kept(notifyStore.setCards(!prefs.cards))} />
        </div>
      </div>
      <div className="ntf-block" data-stg="notify-kinds">
        <Words row={kindsRow} />
        <ul className="pn-list pn-list--tight ntf-kinds">
          {listed.map((kind) => (
            <li className="pn-row" key={kind.id}>
              <div className="pn-name">{t(kind.label)}</div>
              <div className="ntf-choices">
                {channel(kind, 'toast', t('Card'))}
                {soundsAvailable && kind.cue && channel(kind, 'sound', t('Sound'))}
              </div>
            </li>
          ))}
        </ul>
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
      <Words row={row} />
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
        <div className="pn-row" data-stg="notify-quiet-from">{time(fromRow, 'from')}</div>
        <div className="pn-row" data-stg="notify-quiet-to">{time(toRow, 'to')}</div>
      </div>
      <div className="pn-detail ntf-status" role="status">{notice}</div>
    </div>
  )
}

export default { notify: NotifySettings, 'notify-quiet': QuietSettings }
