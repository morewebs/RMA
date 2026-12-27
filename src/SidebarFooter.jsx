import { DeviceMobile, Gear, NotePencil, User } from '@phosphor-icons/react'
import { isPhone } from './cloud.js'
import AppUsage from './AppUsage.jsx'

function Shortcut({ icon: Icon, label, showLabel = false, indicator, ...props }) {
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
        <Icon size={20} />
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

// Teams is a place, not a utility: it lives in the switch at the top of the
// sidebar, which keeps this row to Account and three controls.
export default function SidebarFooter({
  active, chat, web, paired = false, devices, onSelect, onNewChat = null,
}) {
  return (
    <footer className="sb-foot">
      <div className="sb-foot-row" role="group" aria-label="Sidebar shortcuts">
        <Shortcut
          icon={User}
          label="Account"
          showLabel={!onNewChat}
          aria-current={active === 'account' ? 'page' : undefined}
          onClick={() => onSelect('account')}
        />
        <div className="sb-foot-tools">
          {!paired && <AppUsage chat={chat} onMetrics={() => onSelect('metrics')} />}
          {/* On a phone this would only be about the phone in hand. */}
          {!web && !onNewChat && (
            <MobileShortcut devices={devices} open={active === 'mobile'} onClick={() => onSelect('mobile')} />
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
        {onNewChat && (
          <button type="button" className="sb-foot-new" onClick={onNewChat} aria-label="New chat">
            <NotePencil size={22} aria-hidden="true" />
          </button>
        )}
      </div>
    </footer>
  )
}
