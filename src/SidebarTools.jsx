import { Fragment } from 'react'
import {
  CalendarDots, ClockCounterClockwise, GitPullRequest, Globe, Kanban, PuzzlePiece, Robot,
} from '@phosphor-icons/react'
import { isMobile } from './platform.js'
import { DEFAULT_SHORTCUTS, SHORTCUTS, shortcutShown } from './sidebar-tools.js'
import { FEATURE_ICONS } from './features/index.jsx'
import { UpdateBadge } from './PluginUpdates.jsx'

const ICONS = {
  bots: Robot,
  board: Kanban,
  feed: ClockCounterClockwise,
  issues: GitPullRequest,
  automations: CalendarDots,
  skills: PuzzlePiece,
  browser: Globe,
  ...FEATURE_ICONS,
}

export default function SidebarTools({
  active, onSelect, tools = DEFAULT_SHORTCUTS, onBrowser, browserOpen, paired, web = false, children,
}) {
  if (paired) return children
  const current = active === 'plugins' ? 'skills' : active
  const browser = isMobile ? 'browser' : 'browser pane'
  const visible = tools.filter(id => (id !== 'browser' || onBrowser) && shortcutShown(id, { web }))
  if (!visible.length) return null
  return (
    <div className="sb-tools" role="group" aria-label="Workspace tools">
      {visible.map(id => {
        if (id === 'machines') return <Fragment key={id}>{children}</Fragment>
        const Icon = ICONS[id]
        const toggle = id === 'browser'
        const selected = toggle ? browserOpen : current === id
        return (
          <button key={id} type="button" className={`side-tile sb-tool-tile${selected ? ' on' : ''}`}
            aria-current={!toggle && selected ? 'page' : undefined}
            aria-pressed={toggle ? !!browserOpen : undefined}
            title={toggle ? `${browserOpen ? 'Close' : 'Open'} ${browser}` : undefined}
            onClick={toggle ? onBrowser : () => onSelect(id)}>
            <Icon size={18} aria-hidden="true" />
            {SHORTCUTS[id]}
            {id === 'skills' && <UpdateBadge />}
          </button>
        )
      })}
    </div>
  )
}
