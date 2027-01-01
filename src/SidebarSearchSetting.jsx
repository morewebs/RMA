import Toggle from './Toggle.jsx'

export default function SidebarSearchSetting({ mode, onChange }) {
  const inline = mode === 'inline'
  return (
    <div className="pn-row" data-stg="appearance-sidebar-search">
      <div>
        <div className="pn-name">Use inline sidebar search</div>
        <div className="pn-detail">Filter chats and projects in the sidebar instead of opening app-wide search.</div>
      </div>
      <Toggle checked={inline} label="Use inline sidebar search" onChange={() => onChange(inline ? 'palette' : 'inline')} />
    </div>
  )
}
