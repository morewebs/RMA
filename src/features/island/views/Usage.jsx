// App usage in the island: the compact gauge, the header's figures and the card.

import { X } from '@phosphor-icons/react'
import BotFace from '../../../BotFace.jsx'
import { usageView } from '../../../app-usage.js'
import '../../../app-usage.css'
import { HarnessMark } from '../../../brand-marks.jsx'
import { harnessName } from '../../../harness-names.js'
import { t } from '../../../i18n/index.js'
import { UsageDetails } from '../../../UsageDetails.jsx'
import { appUsage, usageWords } from '../usage.js'

const TINT = { green: '#65cf9c', amber: '#f2ba65', red: '#ff8585', unknown: '#606060' }

function Ring({ left }) {
  return (
    <svg className="isl-ring" viewBox="0 0 16 16" aria-hidden="true">
      <circle cx="8" cy="8" r="6" />
      {left != null && <circle cx="8" cy="8" r="6" pathLength="100" strokeDasharray={`${left} 100`} />}
    </svg>
  )
}

/** It sits 58 px from the right beside other faces, else 20 px. */
export function Gauge({ usage, beside, onPress }) {
  const name = `${harnessName(usage.app)} ${usageWords(usage.left)}`
  return (
    <button type="button" className={`isl-gauge is-${usage.band}`} style={{ right: beside ? 58 : 20 }}
      aria-label={name} title={name} onClick={onPress}
      // The press opens the island on the card, not just on the island.
      onPointerDown={(event) => event.stopPropagation()}>
      <Ring left={usage.left} />
      <span>{usage.left == null ? '-' : `${usage.left}%`}</span>
    </button>
  )
}

/** `short` leaves out "left" where the row is narrow; the name still says it. */
export function UsagePills({ apps, accounts, shown, onShow, short }) {
  return apps.map((app) => {
    const usage = appUsage(accounts, app)
    const name = `${harnessName(app)} ${usageWords(usage.left)}`
    return (
      <button key={app} type="button" className={`isl-text-button isl-pill is-${usage.band}`} aria-pressed={shown === app}
        aria-label={name} title={name} onClick={() => onShow(app)}>
        <HarnessMark harness={app} size={12} /><span>{short && usage.left != null ? `${usage.left}%` : usageWords(usage.left)}</span>
      </button>
    )
  })
}

export function UsageCard({ app, accounts, slot, bots, onClose }) {
  const account = usageView(accounts, null).accounts.find((a) => a.app === app && !a.id)
  const key = slot?.id.slice(slot.id.indexOf(':') + 1) ?? app
  const avatar = slot?.id.startsWith('bot:') ? bots.find((bot) => bot.id === key)?.avatar : undefined
  return (
    <section className="isl-card isl-usage-card" aria-label={t('App usage')}>
      <div className="isl-card-head">
        {/* The face wears the colour of what is left. */}
        <BotFace botId={key} avatar={avatar} tint={TINT[appUsage(accounts, app).band]} className="isl-face" />
        <span className="isl-name">{harnessName(app)}</span>
        <button type="button" className="isl-button" aria-label={t('Close')} title={t('Close')} onClick={onClose}>
          <X aria-hidden="true" />
        </button>
      </div>
      {account ? <UsageDetails account={account} now={Date.now()} /> : <p className="isl-note">{t('Not known')}</p>}
    </section>
  )
}
