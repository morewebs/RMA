import { Segmented } from './settings-controls.jsx'
import { SIDEBAR_STYLES } from './sidebar-list.js'
import { useSidebarStyle } from './use-sidebar-style.js'
import Toggle from './Toggle.jsx'

export default function SidebarSearchSetting({ mode, onChange }) {
  const [style, choose] = useSidebarStyle()
  const inline = mode === 'inline'
  return (
    <>
      <div className="pn-row" data-stg="sidebar-style">
        <div>
          <div className="pn-name">Sidebar style</div>
          <div className="pn-detail">Show running and recent chats together across projects, or group chats by project or App.</div>
        </div>
        <Segmented label="Sidebar style" value={style} options={SIDEBAR_STYLES} onChange={choose} />
      </div>
      <div className="pn-row" data-stg="appearance-sidebar-search">
        <div>
          <div className="pn-name">Use inline sidebar search</div>
          <div className="pn-detail">Filter chats and projects in the sidebar instead of opening app-wide search.</div>
        </div>
        <Toggle checked={inline} label="Use inline sidebar search" onChange={() => onChange(inline ? 'palette' : 'inline')} />
      </div>
    </>
  )
}
