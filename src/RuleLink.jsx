import { CalendarDots } from '@phosphor-icons/react'
import { useKeyboard } from './keyboard.jsx'
import { usePrivacyMode } from './privacy.js'
import { ruleOfChat, ruleRequest } from './rule-run.js'
import { useConsole } from './state/console.jsx'

/// The way back from a run's chat to the rule that started it. Nothing for any
/// other chat, for a rule that was removed, and where there is no Automations
/// page to open.
export default function RuleLink({ chatId }) {
  const { automations, sessions } = useConsole()
  const kb = useKeyboard()
  const privacy = usePrivacyMode()
  const rule = ruleOfChat(chatId, { rules: automations, sessions })
  if (!rule || !kb?.available('view-automations')) return null
  return (
    <button type="button" className="ch-meta-item ch-rule" title={privacy ? undefined : `Started by the rule “${rule.name}”`}
      onClick={() => {
        ruleRequest.send(rule.id)
        kb.run('view-automations')
      }}>
      <CalendarDots size={13} aria-hidden="true" />
      <span className="ch-meta-text">Open rule</span>
    </button>
  )
}
