// An App's approval request: what it wants to do, and its own answers. The
// conversation and the island draw the same card.

import { browserTool, isBrowserTool } from './browser-tools.js'
import { isCommandRun } from './command-card.js'
import { machineAsk } from './decision-text.js'
import { isTeamTool, teamTool } from './team.js'

/// A team tool's argument worth reading before saying yes (the brief it
/// starts a worker with, the message it sends), in the words it was written.
export function TeamFacts({ facts }) {
  return facts.detail ? <p className="cv-bt-detail pv">{facts.detail}</p> : null
}

/// What a browser tool did, in words: the element as the agent named it,
/// the address, and the argument worth reading (typed text, a script) -
/// never a JSON dump.
export function BrowserFacts({ facts }) {
  return (
    <>
      {(facts.description || facts.url) && (
        <p className="cv-bt pv">
          {facts.description && <span className="cv-bt-desc">{facts.description}</span>}
          {facts.url && <code className="cv-bt-url">{facts.url}</code>}
        </p>
      )}
      {facts.detail &&
        (facts.mono ? (
          <div className="cv-cmd pv">
            <code className="cv-cmd-text">{facts.detail}</code>
          </div>
        ) : (
          <p className="cv-bt-detail pv">{facts.detail}</p>
        ))}
    </>
  )
}

/// Permission approvals keep their existing action order and wording.
export default function DecisionCard({ item, onAnswer, chatId, sessions, busy, reachable }) {
  const command = isCommandRun(item.input) ? item.input : null
  const team = isTeamTool(item.toolName) ? teamTool(item.toolName, item.input, { ask: true, sessions, chatId }) : null
  const browser = isBrowserTool(item.toolName) ? browserTool(item.toolName, item.input) : null
  const machine = machineAsk(item)
  if (!item.pending) return null
  return (
    <div className="cv-decision">
      {command && (
        <div className="cv-cmd pv">
          {command.description && (
            <span className="cv-cmd-desc">{command.description}</span>
          )}
          <code className="cv-cmd-text">{command.command}</code>
        </div>
      )}
      {team && <TeamFacts facts={team} />}
      {browser && <BrowserFacts facts={browser} />}
      {machine?.description && <p className="cv-bt-detail pv">{machine.description}</p>}
      {item.input && !command && !team && !browser && (
        <div className="cv-decision-io pv">
          <span className="cv-io-label">In</span>
          <code>{typeof item.input === 'string' ? item.input : JSON.stringify(item.input, null, 2)}</code>
        </div>
      )}
      {item.pending && item.options.length === 0 && (
        <p className="cv-decision-nochoice">
          No choices were offered - stop the session to end this turn.
        </p>
      )}
      {item.pending && item.options.length > 0 && (
        <div className="cv-tool-actions" role="group" aria-label="Approval options">
          {item.options.map((option, index) => (
            <button
              key={option.id}
              type="button"
              className={index === 0 ? 'primary' : undefined}
              disabled={busy || !reachable}
              onClick={() => onAnswer(item.id, option.id)}
            >
              {option.label}
            </button>
          ))}
        </div>
      )}
    </div>
  )
}
