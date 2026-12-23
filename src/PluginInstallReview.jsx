import { useId } from 'react'
import { CaretDown, Desktop, Devices, FolderSimple, GitBranch, Shield, Warning } from '@phosphor-icons/react'
import { CLAUDE_PART_LABEL, HOOK_LABEL, POWER_LABEL, RUNTIME_LABEL, SCOPE_HINT, SCOPE_LABEL, contributionLines, reachLines } from './plugins.js'
import { duplicatedNames, projectName } from './projects.js'

function InstallPermissions({ manifest, newPowers, newHooks, newReach }) {
  const hooks = manifest.contributes?.hooks ?? []
  const reach = reachLines(manifest, newReach)
  const AccessIcon = manifest.not_sandboxed ? Warning : Shield
  return (
    <section className="pg-detail-access" data-warning={manifest.not_sandboxed || undefined} aria-label="Permissions">
      <AccessIcon className="pg-detail-access-icon" size={19} aria-hidden="true" />
      <div>
        <h3>Permissions</h3>
        {manifest.not_sandboxed && (
          <p className="pg-detail-warning">Runs outside the sandbox with your account’s permissions. Install only if you trust this source.</p>
        )}
        {(newPowers.length > 0 || newHooks.length > 0 || reach.some((line) => line.isNew)) && <p>This update requests new permissions, marked below.</p>}
        {manifest.powers.length > 0 || hooks.length > 0 || reach.length > 0 ? (
          <ul className="pg-powers">
            {manifest.powers.map((power) => (
              <li key={power}>
                {POWER_LABEL[power] ?? power}
                {newPowers.includes(power) && <span className="pg-new">new</span>}
              </li>
            ))}
            {hooks.map((hook) => (
              <li key={hook}>
                {HOOK_LABEL[hook] ?? hook}
                {newHooks.includes(hook) && <span className="pg-new">new</span>}
              </li>
            ))}
            {reach.map((line) => (
              <li key={line.text} className="pg-reach">
                {line.text}
                {line.isNew && <span className="pg-new">new</span>}
              </li>
            ))}
          </ul>
        ) : <p>No extra permissions declared.</p>}
      </div>
    </section>
  )
}

const scopeIcons = { global: Devices, machine: Desktop, project_local: FolderSimple, project: GitBranch }

function InstallScope({ scopes, scope, onScope, busy }) {
  const id = useId()
  return (
    <div className="pg-install-scope">
      <fieldset disabled={busy}>
        <legend>Install for</legend>
        <div className="pg-scope-list">
          {scopes.map((s) => {
            const Icon = scopeIcons[s] ?? FolderSimple
            return (
              <label className="pg-scope-choice" key={s}>
                <Icon size={19} aria-hidden="true" />
                <span>
                  <strong id={`${id}-${s}`}>{SCOPE_LABEL[s] ?? s}</strong>
                  <span id={`${id}-${s}-hint`}>{SCOPE_HINT[s]}</span>
                </span>
                <input type="radio" name={id + '-scope'} value={s} checked={s === scope} disabled={busy} onChange={() => onScope(s)}
                  aria-labelledby={`${id}-${s}`} aria-describedby={`${id}-${s}-hint`} />
              </label>
            )
          })}
        </div>
      </fieldset>
    </div>
  )
}

export function ProjectStep({ scope, project, projects, onProject, busy, hint = SCOPE_HINT[scope] }) {
  const id = useId()
  const duplicates = duplicatedNames(projects)
  return (
    <div className="pg-detail-body pg-install-scope pg-project-step">
      <fieldset disabled={busy}>
        <legend>Choose a project</legend>
        <p>{hint}</p>
        {projects.length ? (
          <div className="pg-scope-list">
            {projects.map((p, index) => {
              const name = projectName(p)
              return (
                <label className="pg-scope-choice" key={p.id}>
                  <FolderSimple size={19} aria-hidden="true" />
                  <span>
                    <strong>{name}</strong>
                    {duplicates.has(name) && <span className="pv">{p.folders?.[0] ?? p.id}</span>}
                  </span>
                  <input type="radio" name={id} value={p.id} checked={p.id === project}
                    autoFocus={project ? project === p.id : index === 0} onChange={() => onProject(p.id)} />
                </label>
              )
            })}
          </div>
        ) : <p>Add a project first, or go back and choose another install option.</p>}
      </fieldset>
    </div>
  )
}

function InstallFacts({ manifest }) {
  const adds = contributionLines(manifest.contributes)
  return (
    <details className="pg-detail-technical pg-install-facts">
      <summary tabIndex={0}>
        Plugin details
        <CaretDown size={14} aria-hidden="true" />
      </summary>
      {manifest.description && <p className="pg-detail-description">{manifest.description}</p>}
      <dl>
        <div>
          <dt>Runtime</dt>
          <dd>{RUNTIME_LABEL[manifest.runtime] ?? manifest.runtime}</dd>
        </div>
        {manifest.claude_parts.length > 0 && (
          <div>
            <dt>Includes</dt>
            <dd>{manifest.claude_parts.map((part) => CLAUDE_PART_LABEL[part] ?? part).join(', ')}</dd>
          </div>
        )}
        {adds.length > 0 && (
          <div>
            <dt>Adds</dt>
            <dd><ul className="pg-powers">{adds.map((line) => <li key={line}>{line}</li>)}</ul></dd>
          </div>
        )}
        {manifest.entry && (
          <div>
            <dt>Entry point</dt>
            <dd><code className="pg-command pv">{manifest.entry}</code></dd>
          </div>
        )}
      </dl>
    </details>
  )
}

export default function PluginInstallReview({ staged, choosingProject, scope, project, projects, onScope, onProject, busy, error, keepsPlace = false }) {
  const { manifest } = staged
  if (choosingProject) {
    return <ProjectStep scope={scope} project={project} projects={projects ?? []} onProject={onProject} busy={busy} />
  }
  return (
    <div className="pg-detail-body pg-install-body">
      {staged.replaces != null && !keepsPlace && (
        <p className="pg-note">
          {staged.replaces ? 'Replaces your installed version ' + staged.replaces + '.' : 'Replaces your installed copy.'}
        </p>
      )}
      <InstallPermissions manifest={manifest} newPowers={staged.new_powers ?? []} newHooks={staged.new_hooks ?? []} newReach={staged.new_reach} />

      {(manifest.adapted?.length > 0 || manifest.left_out?.length > 0) && (
        <section className="pg-install-notes" aria-label="Compatibility changes">
          <h3>Compatibility changes</h3>
          {manifest.adapted?.length > 0 && (
            <div>
              <h4>Adapted</h4>
              <ul className="pg-powers">
                {manifest.adapted.map((note) => (
                  <li key={note}>{note}.</li>
                ))}
              </ul>
            </div>
          )}
          {manifest.left_out?.length > 0 && (
            <div>
              <h4>Left out</h4>
              <ul className="pg-powers">
                {manifest.left_out.map((note) => (
                  <li key={note}>{note}.</li>
                ))}
              </ul>
            </div>
          )}
        </section>
      )}
      {staged.command && (
        <section className="pg-install-notes" aria-label="Startup command">
          <h3>Runs when a Claude chat starts</h3>
          <code className="pg-command pg-command--block pv">{staged.command.command}</code>
        </section>
      )}

      {!keepsPlace && (
        <InstallScope scopes={staged.scopes ?? ['machine']} scope={scope} onScope={onScope} busy={busy} />
      )}
      <InstallFacts manifest={manifest} />
      {error && <p className="pn-error" role="alert">{error}</p>}
    </div>
  )
}
