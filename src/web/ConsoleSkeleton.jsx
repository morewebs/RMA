import './console-skeleton.css'

function Line({ width, className = '' }) {
  return <span className={`skeleton-shape console-skeleton-line ${className}`} style={{ inlineSize: width }} />
}

function Status({ children }) {
  return <span className="console-skeleton-status" role="status">{children}</span>
}

function ComposerContents({ chat = false }) {
  if (chat) {
    return (
      <div className="cv-foot console-skeleton-tools is-chat">
        <Line width="32px" className="console-skeleton-chip" />
        <Line width="96px" />
        <Line width="32px" className="console-skeleton-chip console-skeleton-send" />
      </div>
    )
  }
  return (
    <>
      <div className="console-skeleton-input">
        <Line width="clamp(84px, 42%, 144px)" />
      </div>
      <div className="nc-foot console-skeleton-tools">
        <Line width="32px" className="console-skeleton-chip" />
        <Line width="72px" className="console-skeleton-chip" />
        <Line width="30px" className="console-skeleton-chip console-skeleton-send" />
      </div>
    </>
  )
}

export function ChatSkeleton() {
  return (
    <div className="chatview console-skeleton" data-skeleton="chat">
      <Status>Loading chat...</Status>
      <div className="ch" aria-hidden="true">
        <div className="ch-title"><Line width="min(55%, 180px)" /></div>
        <div className="ch-meta"><Line width="80px" /><Line width="48px" /></div>
        <div className="ch-actions"><Line width="26px" className="console-skeleton-chip" /></div>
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
        <div className="cv-box"><ComposerContents chat /></div>
      </div>
    </div>
  )
}

export function NewChatSkeleton({ phone = false, children }) {
  return (
    <div className={`newchat console-skeleton${phone ? ' is-phone' : ''}`} data-skeleton="new-chat">
      <Status>{children}</Status>
      <div className="nc-welcome" aria-hidden="true">
        <div className="nc-greeting"><Line width="112px" /></div>
      </div>
      <div className="nc-box" aria-hidden="true"><ComposerContents /></div>
      <div className="nc-under console-skeleton-context" aria-hidden="true">
        <Line width="72px" /><Line width="107px" />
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
            <Line width="27px" className="console-panel-skeleton-mark" />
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
        <Line width="12px" /><Line width={area === 'projects' ? '48%' : '62%'} />
      </div>
    </div>
  )
}
