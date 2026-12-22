// A plan an App asks to carry out: its text, and its title for a short card.

import { t } from '../../i18n/index.js'

/** The first line that says something, without its heading marks. */
export function planTitle(plan) {
  const line = String(plan ?? '').split('\n').map((each) => each.replace(/^[#\s]+/, '').trim()).find(Boolean)
  return line || t('Plan')
}

/** The plan of a Claude Code ExitPlanMode request, or null for any other. */
export function planOf(toolName, input) {
  return toolName === 'ExitPlanMode' && typeof input?.plan === 'string' && input.plan.trim() ? input.plan : null
}
