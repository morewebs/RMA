import { useState } from 'react'
import {
  BookOpen, ClockCounterClockwise, DotsThree, GitPullRequest, Globe, Kanban, PuzzlePiece, Repeat, Robot,
} from '@phosphor-icons/react'
import ContextMenu from './ContextMenu.jsx'
import { isSidebarTool, SIDEBAR_TOOL_GROUPS } from './sidebar-tools.js'

const ICONS = {
  board: Kanban,
  feed: ClockCounterClockwise,
  issues: GitPullRequest,
  automations: Repeat,
  skills: BookOpen,
  plugins: PuzzlePiece,
}

export default function SidebarTools({ active, onSelect, onBrowser, browserOpen }) {
  const [anchor, setAnchor] = useState(null)
  const toolsActive = isSidebarTool(active)
  const items = SIDEBAR_TOOL_GROUPS.flatMap(({ label, items }) => [
    { header: label },
    ...items.map(({ id, label: name }) => {
      const Icon = ICONS[id]
      return {
        label: name,
        icon: <Icon size={15} aria-hidden="true" />,
        hint: active === id ? 'Current' : undefined,
        onSelect: () => onSelect(id),
      }
    }),
  ])
  if (onBrowser) {
    items.push({
      label: browserOpen ? 'Close browser pane' : 'Open browser pane',
      icon: <Globe size={15} aria-hidden="true" />,
      onSelect: onBrowser,
    })
  }
  return (
    <nav className="sb-tools-grid" aria-label="Workspace tools">
      <button type="button" className={`side-tile sb-tool-tile${active === 'bots' ? ' on' : ''}`}
        aria-current={active === 'bots' ? 'page' : undefined} onClick={() => onSelect('bots')}>
        <Robot size={16} aria-hidden="true" />
        Bots
      </button>
      <button type="button" className={`side-tile sb-tool-tile${toolsActive || anchor ? ' on' : ''}`}
        aria-haspopup="menu" aria-expanded={Boolean(anchor)}
        onClick={(event) => setAnchor(anchor ? null : event.currentTarget)}>
        <DotsThree size={17} weight="bold" aria-hidden="true" />
        More tools
      </button>
      {anchor && (
        <ContextMenu anchor={anchor} anchorAlign="left" label="More tools"
          items={items} onClose={() => setAnchor(null)} />
      )}
    </nav>
  )
}
