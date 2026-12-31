import { Fragment } from 'react'
import { DotsThree, PuzzlePiece } from '@phosphor-icons/react'
import BotsBadge from './BotsBadge.jsx'
import { usePhoneLayout } from './phone-layout.js'
import { isMobile } from './platform.js'
import { DEFAULT_SHORTCUTS, SHORTCUTS, shortcutShown } from './sidebar-tools.js'
import { TOOL_ICONS } from './sidebar-tool-icons.js'
import { FEATURE_ICONS } from './features/index.jsx'
import { UpdateBadge } from './PluginUpdates.jsx'

const ICONS = {
  ...TOOL_ICONS,
  ...FEATURE_ICONS,
}

// Three tools share a row on a phone, each with its name on one line.
const PHONE_NAMES = { issues: 'Issues', skills: 'Plugins' }

/** A destination's icon, for the menu behind More. */
export function ToolIcon({ id }) {
  const Icon = ICONS[id] ?? PuzzlePiece
  return <Icon size={14} />
}

export default function SidebarTools({
  active, onSelect, tools = DEFAULT_SHORTCUTS, onBrowser, browserOpen, paired, web = false, children,
  label = 'Workspace tools', more = [], moreOpen = false, onMore = null, onUnpin = null,
}) {
  const phone = usePhoneLayout()
  if (paired) return children
  const current = active === 'plugins' ? 'skills' : active
  const browser = isMobile ? 'browser' : 'browser pane'
  const visible = tools.filter(id => (id !== 'browser' || onBrowser) && shortcutShown(id, { web }))
  const hidden = onMore ? more.flatMap(({ items }) => items.map(({ id }) => id)) : []
  if (!visible.length && !onMore) return null
  return (
    <div className="sb-tools" role="group" aria-label={label}>
      {visible.map(id => {
        if (id === 'machines') return <Fragment key={id}>{children}</Fragment>
        const Icon = ICONS[id]
        const toggle = id === 'browser'
        const selected = toggle ? browserOpen : current === id
        return (
          <button key={id} type="button" className={`side-tile sb-tool-tile${selected ? ' on' : ''}`}
            aria-label={phone && PHONE_NAMES[id] ? SHORTCUTS[id] : undefined}
            aria-current={!toggle && selected ? 'page' : undefined}
            aria-pressed={toggle ? !!browserOpen : undefined}
            title={toggle ? `${browserOpen ? 'Close' : 'Open'} ${browser}` : undefined}
            onContextMenu={onUnpin && ((event) => onUnpin(event, id))}
            onClick={toggle ? onBrowser : () => onSelect(id)}>
            <Icon size={18} aria-hidden="true" />
            {(phone && PHONE_NAMES[id]) || SHORTCUTS[id]}
            {id === 'skills' && <UpdateBadge />}
            {id === 'bots' && <BotsBadge />}
          </button>
        )
      })}
      {/* The way to everything without a row here. A place that is open but has
          no row of its own is shown as being in here, and so is news. */}
      {onMore && (
        <button type="button" className={`side-tile sb-tool-tile${hidden.includes(current) ? ' on' : ''}`}
          aria-haspopup="menu" aria-expanded={moreOpen} onClick={onMore}>
          <DotsThree size={18} weight="bold" aria-hidden="true" />
          More
          {hidden.includes('bots') ? <BotsBadge /> : hidden.includes('skills') && <UpdateBadge />}
        </button>
      )}
    </div>
  )
}
