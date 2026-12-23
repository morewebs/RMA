// Details, install review and enablement are separate controls.

import { useId } from 'react'
import PluginIcon from './PluginIcon.jsx'
import { useConsole } from './state/console.jsx'
import { blockedUpdateNote, needsNewerApp, unavailableNote } from './plugin-updates.js'
import Toggle from './Toggle.jsx'
import { entryState, installedAppId, marketplaceName, notSandboxed, pluginTitle } from './plugins.js'

export function PluginCard({ entry, onInstall, onInspect, enablement, showSource = false }) {
  const id = useId()
  const { plugins } = useConsole()
  if (!entry) return null
  // Waiting for a newer RMA is said in the plugin's details only.
  const blocked = needsNewerApp(entry) ? null : blockedUpdateNote(entry)

  const displayName = pluginTitle(entry.display_name ?? entry.name ?? '')
  const state = entryState(entry)
  const isNotSandboxed = Boolean(entry.not_sandboxed) || notSandboxed(entry)
  const source = showSource && (marketplaceName(entry.marketplace) || entry.from || entry.author)
  const canToggle = Boolean(entry.id && enablement?.set) && typeof entry.installed?.enabled === 'boolean'
  const toggleError = enablement?.error?.id === entry.id ? enablement.error?.message : null
  const describedBy = [
    entry.description && `${id}-description`,
    source && `${id}-source`,
    isNotSandboxed && `${id}-warning`,
    blocked && `${id}-blocked`,
  ].filter(Boolean).join(' ') || undefined

  return (
    <div className="pg-card">
      <button
        type="button"
        className="pg-card-main"
        aria-haspopup="dialog"
        aria-labelledby={id}
        aria-describedby={describedBy}
        onClick={() => onInspect?.(entry)}
      >
        <PluginIcon name={displayName} id={entry.id} category={entry.category} icon={entry.icon_data_url} harness={installedAppId(plugins, entry.id)} size={36} />
        <span className="pg-card-body">
          <span className="pg-card-name" id={id}>{displayName}</span>
          {entry.description && (
            <span className="pg-card-desc" id={`${id}-description`}>{entry.description}</span>
          )}
          {(source || isNotSandboxed || blocked) && (
            <span className="pg-card-meta">
              {source && <span className="pg-card-meta-text" id={`${id}-source`}>{source}</span>}
              {isNotSandboxed && (
                <span className="pg-chip pg-warn" id={`${id}-warning`} title="Runs as you, not sandboxed">
                  Not sandboxed
                </span>
              )}
              {blocked && (
                <span className="pg-card-meta-text" id={`${id}-blocked`} title={blocked}>
                  Update cannot be installed
                </span>
              )}
            </span>
          )}
        </span>
      </button>
      <div className="pg-card-action">
        {state === 'available' && (
          <button
            type="button"
            className="pn-btn pn-btn--compact pg-card-btn pg-card-btn--install"
            aria-label={`Install ${displayName}`}
            onClick={() => onInstall?.(entry)}
          >
            <span>Install</span>
          </button>
        )}
        {state === 'update' && (
          <button
            type="button"
            className="pn-btn pn-btn--compact pg-card-btn pg-card-btn--update"
            aria-label={`Update ${displayName}`}
            onClick={() => onInstall?.(entry)}
          >
            Update
          </button>
        )}
        {canToggle && (
          <Toggle
            variant="inline"
            checked={entry.installed.enabled}
            label={`Enable ${displayName}${source ? ` (${source})` : ''}`}
            pending={Boolean(enablement?.pending)}
            onChange={() => enablement.set(entry.id, !entry.installed.enabled)}
          />
        )}
        {state === 'installed' && !canToggle && (
          <span className="pg-card-status pg-card-status--installed">Installed</span>
        )}
        {state === 'unavailable' && (
          <span className="pg-card-status" title={unavailableNote(entry) ?? undefined}>
            {needsNewerApp(entry) ? 'Needs a newer RMA' : 'Can\u2019t install'}
          </span>
        )}
      </div>
      {toggleError && <p className="pn-error pg-switch-error" role="alert">{toggleError}</p>}
    </div>
  )
}

export default PluginCard
