// What the Machines screens are made of. A row is the row of an App account:
// a mark, a name over one quiet line, and what can be done at its right end.

import { AppleLogo, Desktop, DeviceMobile, Globe, LinuxLogo, WindowsLogo } from '@phosphor-icons/react'
import { isPhone } from '../cloud.js'
import { isBrowser } from './machine-line.js'

const SYSTEMS = { linux: LinuxLogo, macos: AppleLogo, windows: WindowsLogo }

export function SystemMark({ device, size = 20 }) {
  const Mark = isBrowser(device) ? Globe : isPhone(device) ? DeviceMobile : SYSTEMS[device.platform] ?? Desktop
  return <Mark size={size} weight={size > 24 ? 'regular' : 'fill'} aria-hidden="true" />
}

/** `onOpen` makes the whole row the way to what it names, and `action` the word at its end. */
export function Row({ mark = null, name, meta = null, tone = undefined, onOpen = null, action = null, children = null, ...rest }) {
  const Whole = onOpen ? 'button' : 'div'
  return (
    <Whole className={`dv-apps-account-row mc-row${onOpen ? ' mc-row-open' : ''}`} {...(onOpen ? { type: 'button', onClick: onOpen } : {})} {...rest}>
      <span className="dv-apps-account-icon" aria-hidden="true">{mark}</span>
      <span className="dv-apps-account-name">
        <span>{name}</span>
        {meta && <span className="dv-apps-account-meta" data-tone={tone}>{meta}</span>}
      </span>
      {action && <span className="dv-act" aria-hidden="true">{action}</span>}
      {children && <span className="dv-apps-account-controls">{children}</span>}
    </Whole>
  )
}

export function Part({ title, children }) {
  return (
    <section className="mc-part">
      <h2>{title}</h2>
      {children}
    </section>
  )
}
