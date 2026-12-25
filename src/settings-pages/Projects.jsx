import { useState } from 'react'
import { Plus } from '@phosphor-icons/react'
import { errorCopy } from '../error-copy.js'
import { usePrivacyMode } from '../privacy.js'
import { projectName } from '../projects.js'
import { armRow, clearRow, rowIsArmed } from '../row-confirm.js'
import { SettingsGroup } from '../settings-controls.jsx'
import { useConsole } from '../state/console.jsx'
import Toggle from '../Toggle.jsx'
import Page, { PageNote } from './Page.jsx'
import { useEachVisit, usePrefs, useShell } from './shell.js'

export default function Projects({ onAddProject }) {
  const { focusPage } = useShell()
  const privacy = usePrivacyMode()
  const { projects: projectsList, removeProject } = useConsole()
  const { prefs, setPref, note } = usePrefs()
  // The project waiting on a "remove?" answer. Removing one keeps its chats
  // and never touches the folder, but there is no undo, so the chip arms the
  // row first. row-confirm.js owns the rule (one armed row at a time, no id,
  // no arming) so this list and the sidebar cannot drift apart.
  const [armedProject, setArmedProject] = useState(null)
  useEachVisit(() => setArmedProject(clearRow()))
  const [removingProject, setRemovingProject] = useState(null)
  const [projectError, setProjectError] = useState(null)
  const confirmProjectRemoval = async (id) => {
    if (removingProject != null) return
    setArmedProject(clearRow())
    setRemovingProject(id)
    setProjectError(null)
    focusPage()
    try {
      await removeProject(id)
    } catch (err) {
      setProjectError(errorCopy(err))
    } finally {
      setRemovingProject(null)
    }
  }

  return (
    <Page
      id="confirmations"
      title="Projects"
      lead="Manage the folders that organize your chats and what happens when chats move."
      machine
    >
      <SettingsGroup data-stg="new-tasks-projects">
        {projectError && <p className="pn-error stg-project-error" role="alert">{projectError}</p>}
        {projectsList.map((p) => {
          const name = projectName(p)
          const armed = rowIsArmed(armedProject, p.id)
          return (
            <div
              className="pn-row"
              key={p.id}
              onBlur={(e) => {
                if (armed && e.relatedTarget && !e.currentTarget.contains(e.relatedTarget)) {
                  setArmedProject(clearRow())
                }
              }}
              onKeyDown={(e) => {
                if (armed && e.key === 'Escape') {
                  e.preventDefault()
                  setArmedProject(clearRow())
                  e.currentTarget.querySelector('[data-project-remove]')?.focus()
                }
              }}
            >
              <div>
                <div className="pn-name pv">{name}</div>
                <div className="pn-detail">
                  {armed
                    ? 'The project goes; its chats move to Chats and the folder on disk is never touched.'
                    : <span className="pv">{p.folders[0]}</span>}
                </div>
              </div>
              <div className="pn-actions">
                <button
                  type="button"
                  className="pn-btn"
                  data-project-remove
                  disabled={removingProject != null}
                  aria-label={armed ? 'Keep project' : privacy ? 'Remove project' : `Remove project ${name}`}
                  onClick={() => setArmedProject((current) => armed ? clearRow() : armRow(current, p.id))}
                >
                  {armed ? 'Keep' : removingProject === p.id ? 'Removing…' : 'Remove'}
                </button>
                {armed && (
                  <button
                    type="button"
                    className="pn-btn pn-btn--danger"
                    aria-label={privacy ? 'Remove this project' : `Remove the project ${name}`}
                    onClick={() => confirmProjectRemoval(p.id)}
                  >
                    Remove it
                  </button>
                )}
              </div>
            </div>
          )
        })}
        {onAddProject ? (
          <button type="button" className="stg-add-row" onClick={onAddProject}>
            <Plus size={16} aria-hidden="true" />Add a project
          </button>
        ) : !projectsList.length && <p className="pn-empty">No projects yet.</p>}
      </SettingsGroup>
      <SettingsGroup>
        <div className="pn-row" data-stg="confirmations-move">
          <div>
            <div className="pn-name">Ask before moving a chat</div>
            <div className="pn-detail">
              Says which folder the agent works in next before a chat moves to another project.
            </div>
          </div>
          <Toggle
            checked={prefs.ask_move_chat}
            onChange={() => setPref({ ask_move_chat: !prefs.ask_move_chat })}
            label="Ask before moving a chat"
          />
        </div>
      </SettingsGroup>
      <PageNote>{note}</PageNote>
    </Page>
  )
}
