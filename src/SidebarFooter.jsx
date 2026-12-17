import { DeviceMobile, Gear, User, UsersThree } from '@phosphor-icons/react'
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

// Teams is one place, always a press away. A dot says a team is waiting
// for you: an invitation, or a team open to your company's domain.
function TeamsShortcut({ open, offers, onClick }) {
  const waiting = offers > 0 ? `${offers} ${offers === 1 ? 'team is' : 'teams are'} waiting for you` : null
  return (
    <Shortcut
      icon={UsersThree}
      label="Teams"
      title={waiting ? `Teams: ${waiting}` : 'Teams'}
      aria-description={waiting ?? undefined}
      aria-current={open ? 'page' : undefined}
      indicator={waiting && <span className="sb-teams-dot" />}
      onClick={onClick}
    />
  )
}

export default function SidebarFooter({
  active, chat, web, paired = false, teamOffers = 0, devices, onSelect,
}) {
  return (
    <footer className="sb-foot">
      <div className="sb-foot-row" role="group" aria-label="Sidebar shortcuts">
        <Shortcut
          icon={User}
          label="Account"
          showLabel
          aria-current={active === 'account' ? 'page' : undefined}
          onClick={() => onSelect('account')}
        />
        <div className="sb-foot-tools">
          {!paired && <AppUsage chat={chat} onMetrics={() => onSelect('metrics')} />}
          {!paired && <TeamsShortcut open={active === 'teams'} offers={teamOffers} onClick={() => onSelect('teams')} />}
          {!web && (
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
      </div>
    </footer>
  )
}
