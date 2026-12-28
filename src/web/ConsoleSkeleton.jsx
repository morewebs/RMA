import { ArrowUp, DotsThree, Plus } from '@phosphor-icons/react'
import { usePhoneLayout } from '../phone-layout.js'
import { SlashKey } from '../SlashKey.jsx'
import './console-skeleton.css'

// What the console already knows stands here as it will be, only quieter, in
// the app's own classes. A bar is for what it does not know yet.

function Line({ width, className = '' }) {
  return <span className={`skeleton-shape console-skeleton-line ${className}`} style={{ inlineSize: width }} />
}

function Status({ children }) {
  return <span className="console-skeleton-status" role="status">{children}</span>
}

function Start() {
  return (
    <div className="ca-start console-skeleton-known">
      <span className="nc-meta ca-attach"><Plus size={21} /></span>
      <span className="nc-meta ca-attach ca-slash"><SlashKey size={21} /></span>
    </div>
  )
}

function Send() {
  return <button type="button" className="nc-send console-skeleton-known" disabled tabIndex={-1}><ArrowUp size={18} weight="bold" /></button>
}

function Message({ children }) {
  return <textarea className="console-skeleton-known" placeholder={children} rows={1} readOnly tabIndex={-1} />
}

function Mark({ children }) {
  return (
    <svg className="nc-destination-mark console-skeleton-known" width="16" height="16" viewBox="0 0 16 16" fill="none"
      stroke="currentColor" strokeWidth="1.25" strokeLinecap="round" strokeLinejoin="round">
      {children}
    </svg>
  )
}

export function ChatSkeleton() {
  const phone = usePhoneLayout()
  return (
    <div className="chatview console-skeleton" data-skeleton="chat">
      <Status>Loading chat...</Status>
      <div className="ch" aria-hidden="true">
        <div className="ch-title"><Line width="min(55%, 180px)" /></div>
        <div className="ch-meta"><Line width="80px" /></div>
      </div>
      <div className="cv-scroll" aria-hidden="true">
        <div className="cv-thread">
          <div className="cv-user console-skeleton-message"><Line width="100%" /></div>
          <div className="console-skeleton-reply">
            <Line width="88%" /><Line width="72%" /><Line width="48%" />
          </div>
        </div>
      </div>
      <div className="cv-composer" aria-hidden="true">
        <div className="cv-box">
          <div className={`cv-foot${phone ? ' is-compact-composer is-stacked' : ' is-full'}`}>
            <Start />
            <Message>Send a message</Message>
            <div className="nc-send-group"><Send /></div>
          </div>
        </div>
        <div className="cv-under" />
      </div>
    </div>
  )
}

export function NewChatSkeleton({ phone = false, children }) {
  return (
    <div className={`newchat console-skeleton${phone ? ' is-phone' : ''}`} data-skeleton="new-chat">
      <Status>{children}</Status>
      <div className="nc-welcome" aria-hidden="true">
        <div className="nc-headline">
          {!phone && <div className="nc-greeting"><span className="console-skeleton-known">New chat</span></div>}
        </div>
      </div>
      <div className="cv-composer" aria-hidden="true">
        <div className="nc-above">
          <span className="nc-meta">
            <Mark><rect x="1.75" y="2.5" width="12.5" height="8.5" rx="1.75" /><path d="M8 11v2.5M5.25 13.5h5.5" /></Mark>
            <Line width="83px" />
          </span>
          {/* The startup screen knows the folder, and says it the same way. */}
          <span className="nc-meta nc-place">
            <Mark><path d="M2 5a1.5 1.5 0 0 1 1.5-1.5h2.7l1.5 1.7h4.8A1.5 1.5 0 0 1 14 6.7v5a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 11.7Z" /></Mark>
            <b className="nc-context-label startup-place console-skeleton-known" />
            <span className="skeleton-shape startup-place-unknown" />
          </span>
          <span className="nc-above-end console-skeleton-known">
            <span className="nc-meta nc-more"><DotsThree size={18} weight="bold" /></span>
          </span>
        </div>
        <div className="cv-box">
          <div className={`cv-foot${phone ? ' is-compact-composer is-stacked' : ' is-full'}`}>
            <Start />
            <Message>Describe the task</Message>
            <div className="nc-pickers console-skeleton-pickers">
              <Line width={phone ? '14px' : '94px'} />
              <Line width={phone ? '100px' : '110px'} className="console-skeleton-model" />
              <Line width={phone ? '14px' : '60px'} />
            </div>
            <div className="nc-send-group"><Send /></div>
          </div>
        </div>
        <div className="cv-under" />
      </div>
    </div>
  )
}

export function PanelSkeleton({ label, className = '' }) {
  return (
    <div className={`console-panel-skeleton ${className}`.trim()} data-skeleton="panel">
      <Status>{label}</Status>
      <div className="console-panel-skeleton-rows" aria-hidden="true">
        {[42, 57, 36].map((width) => (
          <div className="console-panel-skeleton-row" key={width}>
            <Line width="14px" className="console-panel-skeleton-mark" />
            <div className="console-panel-skeleton-label">
              <Line width={`${width}%`} /><Line width="27%" />
            </div>
            <Line width="44px" />
          </div>
        ))}
      </div>
    </div>
  )
}

export function SidebarSkeleton({ area, nested = false, children }) {
  return (
    <div className={`sb-empty console-skeleton-row${nested ? ' sb-project-empty' : ''}`} data-skeleton={area}>
      <Status>{children}</Status>
      <div className="console-skeleton-row-shape" aria-hidden="true">
        <Line width="14px" className="console-panel-skeleton-mark" /><Line width={area === 'projects' ? '48%' : '62%'} />
      </div>
    </div>
  )
}
