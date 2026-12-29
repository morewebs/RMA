// Catalog overview. The next dialog reads the plugin before asking for approval.
import { useRef } from 'react'
import { ArrowRight, ArrowSquareOut, CaretDown, Shield, Warning, X } from '@phosphor-icons/react'
import PluginIcon from './PluginIcon.jsx'
import { useConsole } from './state/console.jsx'
import { blockedUpdateNote, needsNewerApp, unavailableNote } from './plugin-updates.js'
import { useHereWords } from './here-words.js'
import { CLAUDE_PART_LABEL, POWER_LABEL, RUNTIME_LABEL, entryState, installedAppId, marketplaceName, notSandboxed, pluginTitle } from './plugins.js'
import { openExternal, webLink } from './platform.js'
import { useBack } from './use-back.js'
import { useDialog } from './dialog-focus.js'
import './devices.css'
import './plugins.css'

function TechnicalDetails({ entry, technicalId }) {
  const facts = [
    ['Marketplace', marketplaceName(entry.marketplace)],
    ['Source', entry.from || (!entry.marketplace && entry.source_kind)],
    ['Runtime', RUNTIME_LABEL[entry.runtime] ?? entry.runtime],
    ['Includes', entry.claude_parts?.map((part) => CLAUDE_PART_LABEL[part] ?? part).join(', ')],
    ['Version', entry.version],
    ['Plugin ID', technicalId],
  ].filter(([, value]) => value)

  if (!facts.length) return null
  return (
    <details className="pg-detail-technical">
      <summary tabIndex={0}>
        Technical details
        <CaretDown size={14} aria-hidden="true" />
      </summary>
      <dl>
        {facts.map(([label, value]) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd className={label === 'Source' || label === 'Plugin ID' ? 'pv' : undefined}>{value}</dd>
          </div>
        ))}
      </dl>
    </details>
  )
}

export function PluginDetailModal({ entry, onClose, onInstall }) {
  const here = useHereWords()
  const panelRef = useRef(null)
  const { plugins } = useConsole()
  const handleClose = () => onClose?.()
  useBack(Boolean(entry), handleClose)
  useDialog(panelRef, handleClose, { open: Boolean(entry) })

  if (!entry) return null

  const displayName = pluginTitle(entry.display_name ?? entry.name ?? '') || 'Plugin details'
  const technicalId = entry.id ?? entry.name ?? ''
  const state = entryState(entry)
  const canReview = state === 'available' || state === 'update'
  const isNotSandboxed = Boolean(entry.not_sandboxed) || notSandboxed(entry)
  const AccessIcon = isNotSandboxed ? Warning : Shield
  const homepage = webLink(entry.homepage)

  const review = () => {
    onInstall?.(entry)
    handleClose()
  }

  return (
    <div className="dv-modal-backdrop" onMouseDown={(e) => {
      if (e.target === e.currentTarget) handleClose()
    }}>
      <div
        className="dv-modal pg-detail-modal"
        ref={panelRef}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-label={displayName}
      >
        <header className="pg-detail-header">
          <PluginIcon name={displayName} id={technicalId} category={entry.category} icon={entry.icon_data_url} harness={installedAppId(plugins, entry.id)} size={46} />
          <div className="pg-detail-identity">
            <h2>{displayName}</h2>
            {entry.author && <p>By {entry.author}</p>}
          </div>
          <button type="button" className="dv-modal-close" onClick={handleClose} title="Close" aria-label="Close">
            <X size={16} />
          </button>
        </header>

        <div className="pg-detail-body">
          {entry.description && <p className="pg-detail-description">{entry.description}</p>}
          <section className="pg-detail-access" data-warning={isNotSandboxed || undefined} aria-label="Permissions">
            <AccessIcon className="pg-detail-access-icon" size={19} aria-hidden="true" />
            <div>
              <h3>Permissions</h3>
              {isNotSandboxed && <p className="pg-detail-warning">Runs as you, outside the sandbox.</p>}
              {entry.powers == null ? (
                <p>{canReview
                  ? 'You can check what this plugin requests before you approve it.'
                  : 'This catalog does not list this plugin’s permissions.'}</p>
              ) : entry.powers.length > 0 ? (
                <ul className="pg-powers">
                  {entry.powers.map((power) => <li key={power}>{here(POWER_LABEL[power] ?? power)}</li>)}
                </ul>
              ) : (
                <p>No extra permissions declared.</p>
              )}
            </div>
          </section>

          <TechnicalDetails entry={entry} technicalId={technicalId} />
          {state === 'unavailable' && entry.why_not && <p className="pg-detail-unavailable">{unavailableNote(entry)}</p>}
          {blockedUpdateNote(entry) && <p className="pg-detail-unavailable">{blockedUpdateNote(entry)}</p>}
        </div>

        <footer className="pg-detail-footer">
          {homepage && (
            <button type="button" className="dv-act pg-detail-website" title={homepage} onClick={() => openExternal(homepage).catch(() => {})}>
              Website
              <ArrowSquareOut size={14} aria-hidden="true" />
            </button>
          )}
          <div className="pg-detail-next">
            {canReview ? (
              <button type="button" className="dv-act primary pg-detail-primary" onClick={review}>
                {state === 'update' ? 'Review update' : 'Review install'}
                <ArrowRight size={14} aria-hidden="true" />
              </button>
            ) : (
              <span className="pg-detail-status" data-installed={state === 'installed' || undefined}>
                {state === 'installed' ? 'Installed' : needsNewerApp(entry) ? 'Needs a newer RMA' : 'Can’t install'}
              </span>
            )}
          </div>
        </footer>
      </div>
    </div>
  )
}

export default PluginDetailModal
