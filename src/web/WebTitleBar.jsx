import { useState } from 'react'
import { ArrowLeft, ArrowRight, CaretDown, Chats, Desktop, GearSix, Info, Layout, List, Plus, SidebarSimple } from '@phosphor-icons/react'
import AboutModal from '../AboutModal.jsx'
import { useConsole } from '../state/console.jsx'
import PickerMenu from '../PickerMenu.jsx'
import { SplashMark } from '../Splash.jsx'
import { machinesOf } from './devices.js'

// The desktop's titlebar without Tauri: no drag region, no caption buttons,
// and no window API. The sidebar toggle, in-app back/forward and the name
// are the whole bar.
export default function WebTitleBar({
  sidebarOpen,
  onToggleSidebar,
  onBack,
  onForward,
  canBack,
  canForward,
  phone = false,
  onNewChat,
  onSplit = null,
  workspaceLayoutOpen = false,
  scope = null,
  onScope = null,
  onChats = null,
  onSettings = null,
  onDevices = null,
}) {
  const { api, capabilities, devices, devicesAnswered } = useConsole()
  const [about, setAbout] = useState(false)
  const [picker, setPicker] = useState(null)
  const sidebarLabel = sidebarOpen ? 'Collapse the sidebar' : 'Expand the sidebar'
  const layoutControl = onSplit && (
    <button type="button" className="web-tb-toggle" data-picker="workspace-layout" onClick={onSplit}
      title="Workspace layout" aria-label="Workspace layout" aria-haspopup="menu" aria-expanded={workspaceLayoutOpen}>
      <Layout size={18} aria-hidden="true" />
    </button>
  )
  if (onScope) {
    const machines = machinesOf({ devices })
    const current = machines.find((device) => device.id === scope)
    const items = [{ id: 'all', name: 'All chats', detail: 'Across your devices' }, ...machines.map((device) => ({
      id: device.id, name: device.name, detail: device.online ? 'Online' : 'Offline', veiled: true,
    }))]
    return (
      <header className={'web-titlebar rma-workbar' + (phone ? ' web-titlebar--phone' : '')}>
        <button type="button" className="web-tb-toggle" onClick={onToggleSidebar} aria-label={sidebarLabel} aria-expanded={sidebarOpen}>
          {phone ? <List size={22} /> : <SidebarSimple size={19} />}
        </button>
        <button type="button" className="rma-workbar-brand" onClick={onChats} aria-label="Open chats"><SplashMark /><span>RMA</span></button>
        <button type="button" className="rma-scope-trigger" aria-label={'Workspace: ' + (scope ? current?.name ?? 'Device' : 'All chats')}
          aria-haspopup="listbox" aria-expanded={Boolean(picker)} onClick={(event) => setPicker(picker ? null : event.currentTarget)}>
          {scope ? <Desktop size={17} aria-hidden="true" /> : <Chats size={17} aria-hidden="true" />}
          <span className={scope ? 'pv' : undefined}>{scope ? current?.name ?? 'Device' : 'All chats'}</span>
          <CaretDown size={13} aria-hidden="true" />
        </button>
        {picker && <PickerMenu label="Switch workspace" items={items} selectedId={scope ?? 'all'} opener={picker}
          onClose={() => setPicker(null)} onChoose={(id) => { setPicker(null); onScope(id === 'all' ? null : id) }}
          renderIcon={(item) => item.id === 'all' ? <Chats size={18} /> : <Desktop size={18} />}
          note={devicesAnswered && !machines.length ? 'No computers linked yet.' : undefined}
          hideSearch={machines.length < 5} portal wide className="rma-scope-menu"
          footer={<button type="button" className="rma-device-settings" onClick={() => { setPicker(null); onDevices() }}>Manage devices</button>} />}
        <div className="rma-workbar-actions">
          {!phone && canBack && <button type="button" className="web-tb-toggle" onClick={onBack} aria-label="Back"><ArrowLeft size={17} /></button>}
          {!phone && canForward && <button type="button" className="web-tb-toggle" onClick={onForward} aria-label="Forward"><ArrowRight size={17} /></button>}
          {layoutControl}
          {phone && <button type="button" className="web-tb-toggle" onClick={onNewChat} aria-label="New chat"><Plus size={21} /></button>}
          <button type="button" className="web-tb-toggle" onClick={onSettings} aria-label="Settings" title="Settings"><GearSix size={phone ? 21 : 18} /></button>
        </div>
      </header>
    )
  }
  if (phone) {
    return (
      <header className="web-titlebar web-titlebar--phone">
        <button type="button" className="web-tb-toggle" onClick={onToggleSidebar}
          aria-label={sidebarLabel} aria-expanded={sidebarOpen}>
          <List size={23} />
        </button>
        <div className="web-tb-title">RMA</div>
        {canBack && <button type="button" className="web-tb-toggle" onClick={onBack} aria-label="Back">
          <ArrowLeft size={21} />
        </button>}
        <button type="button" className="web-tb-toggle" onClick={onNewChat} aria-label="New chat">
          <Plus size={23} />
        </button>
        <button type="button" className="web-tb-toggle" onClick={() => setAbout(true)} aria-label="About RMA">
          <Info size={21} />
        </button>
        {about && <AboutModal api={api} onClose={() => setAbout(false)} daemonVersion={capabilities?.daemon ?? null} />}
      </header>
    )
  }
  return (
    <header className="web-titlebar">
      <div className="web-tb-left">
        <button
          type="button"
          className="web-tb-toggle"
          onClick={onToggleSidebar}
          title={sidebarLabel}
          aria-label={sidebarLabel}
          aria-expanded={sidebarOpen}
        >
          <SidebarSimple size={16} weight="duotone" />
        </button>
        <button
          type="button"
          className="web-tb-toggle"
          onClick={onBack}
          disabled={!canBack}
          title="Back"
          aria-label="Back"
        >
          <ArrowLeft size={16} weight="bold" />
        </button>
        <button
          type="button"
          className="web-tb-toggle"
          onClick={onForward}
          disabled={!canForward}
          title="Forward"
          aria-label="Forward"
        >
          <ArrowRight size={16} weight="bold" />
        </button>
      </div>
      <div className="web-tb-title">
        RMA
        <button
          type="button"
          className="web-tb-info"
          onClick={() => setAbout(true)}
          title="About RMA"
          aria-label="About RMA"
        >
          <Info size={14} weight="duotone" />
        </button>
      </div>
      <div className="web-tb-right">
        {layoutControl}
      </div>
      {about && (
        <AboutModal api={api} onClose={() => setAbout(false)} daemonVersion={capabilities?.daemon ?? null} />
      )}
    </header>
  )
}
