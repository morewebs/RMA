import { ChartLineUp, DeviceMobile, Gear, SquaresFour, User } from '@phosphor-icons/react'
import { isPhone } from './cloud.js'
import { isMobile } from './platform.js'

function Shortcut({ icon: Icon, iconWeight, label, showLabel = false, indicator, ...props }) {
  return (
    <button
      type="button"
      className="sb-foot-shortcut"
      data-labeled={showLabel || undefined}
      aria-label={showLabel ? undefined : label}
      title={showLabel ? undefined : label}
      {...props}
    >
      <span className="sb-foot-icon" aria-hidden="true">
        <Icon size={18} weight={iconWeight} />
        {indicator}
      </span>
      {showLabel && <span>{label}</span>}
    </button>
  )
}

function MobileShortcut({ devices, open, onClick }) {
  const phones = (devices ?? []).filter(isPhone)
  const online = phones.filter((phone) => phone.online).length
  let status
  if (phones.length === 1) status = online ? 'Phone online' : 'Phone away'
  if (phones.length > 1) status = online ? `Phones online: ${online} of ${phones.length}` : 'Phones away'

  return (
    <Shortcut
      icon={DeviceMobile}
      label="Mobile"
      title={status ? `Mobile: ${status}` : 'Mobile'}
      aria-description={status}
      aria-haspopup="dialog"
      aria-expanded={open}
      indicator={status && <span className="sb-phone-dot" data-online={online > 0} />}
      onClick={onClick}
    />
  )
}

export default function SidebarFooter({
  active, web, paired = false, teamsActive, devices, onSelect, onWorkspaceLayout, workspaceLayoutOpen,
}) {
  return (
    <footer className="sb-foot">
      <div className="sb-foot-row" role="group" aria-label="Sidebar shortcuts">
        <Shortcut
          icon={User}
          iconWeight="light"
          label="Account"
          showLabel
          aria-current={active === 'account' ? 'page' : undefined}
          onClick={() => onSelect('account')}
        />
        <div className="sb-foot-tools">
          {!web && !teamsActive && (
            <MobileShortcut devices={devices} open={active === 'mobile'} onClick={() => onSelect('mobile')} />
          )}
          {!paired && !teamsActive && (
            <Shortcut
              icon={ChartLineUp}
              label="Metrics"
              aria-haspopup="dialog"
              aria-expanded={active === 'metrics'}
              onClick={() => onSelect('metrics')}
            />
          )}
          {!teamsActive && !paired && !isMobile && onWorkspaceLayout && (
            <Shortcut
              icon={SquaresFour}
              label="Workspace layout"
              data-picker="workspace-layout"
              aria-haspopup="menu"
              aria-expanded={workspaceLayoutOpen}
              onClick={onWorkspaceLayout}
            />
          )}
          <Shortcut
            icon={Gear}
            label="Settings"
            aria-current={paired && active === 'settings' ? 'page' : undefined}
            aria-haspopup={paired ? undefined : 'dialog'}
            aria-expanded={paired ? undefined : active === 'settings'}
            onClick={() => onSelect('settings')}
          />
        </div>
      </div>
    </footer>
  )
}
