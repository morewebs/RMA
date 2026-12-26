import { ArrowUp, Plus, SlidersHorizontal } from '@phosphor-icons/react'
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
      <span className="nc-meta ca-attach ca-slash"><span>/</span></span>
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
          <div className="cv-foot is-full">
            <Start />
            <Message>Send a message</Message>
            <div className="nc-send-group"><Send /></div>
          </div>
        </div>
      </div>
    </div>
  )
}

export function NewChatSkeleton({ phone = false, children }) {
  return (
    <div className={`newchat console-skeleton${phone ? ' is-phone' : ''}`} data-skeleton="new-chat">
      <Status>{children}</Status>
      <div className="nc-welcome" aria-hidden="true">
        <div className="nc-greeting console-skeleton-known">New chat</div>
        {phone && <div className="nc-account-slot" />}
      </div>
      <div className="nc-above" aria-hidden="true">
        <div className="nc-below">
          <div className="nc-device">
            <span className="nc-meta">
              <Mark><path d="M2 5a1.5 1.5 0 0 1 1.5-1.5h2.7l1.5 1.7h4.8A1.5 1.5 0 0 1 14 6.7v5a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 11.7Z" /></Mark>
              <Line width="60px" />
            </span>
          </div>
          <div className="nc-device">
            <span className="nc-meta">
              <Mark><rect x="1.75" y="2.5" width="12.5" height="8.5" rx="1.75" /><path d="M8 11v2.5M5.25 13.5h5.5" /></Mark>
              <Line width="83px" />
            </span>
          </div>
        </div>
      </div>
      <div className="nc-box" aria-hidden="true">
        <Message>Describe the task</Message>
        <div className="nc-foot">
          <Start />
          <div className="nc-pickers console-skeleton-pickers">
            <Line width={phone ? '14px' : '94px'} />
            <Line width={phone ? '14px' : '110px'} />
          </div>
          <div className="nc-send-group">
            {phone
              ? <span className="nc-mobile-options console-skeleton-known"><SlidersHorizontal size={20} /></span>
              : <Line width="60px" />}
            <Send />
          </div>
        </div>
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
