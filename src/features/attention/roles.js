// What an approval's option does, across the words each App uses. Anything not
// recognised is `other`, which no key and no quick surface ever picks.

const BY_ID = {
  allow: 'allow', accept: 'allow', once: 'allow', allow_once: 'allow',
  always: 'always', acceptForSession: 'always', allow_always: 'always', always_allow: 'always',
  plan_auto: 'allow', plan_manual: 'allow',
  deny: 'deny', decline: 'deny', reject: 'deny', reject_once: 'deny', plan_change: 'deny',
}
const BY_KIND = { allow_once: 'allow', allow_always: 'always', reject_once: 'deny', reject_always: 'other' }

/**
 * `request` is the decision's harness request: an ACP App names its options
 * freely and says what they are in a `kind` there.
 */
export function optionRole(option, request = null) {
  const offered = Array.isArray(request?.options) ? request.options : []
  const kind = offered.find((each) => each?.optionId === option?.id)?.kind
  if (kind && Object.hasOwn(BY_KIND, kind)) return BY_KIND[kind]
  // Pi's confirm speaks in booleans.
  if (request?.type === 'extension_ui_request' && option?.id === 'true') return 'allow'
  if (request?.type === 'extension_ui_request' && option?.id === 'false') return 'deny'
  return Object.hasOwn(BY_ID, option?.id ?? '') ? BY_ID[option.id] : 'other'
}

/** Away from the computer, a secret can be refused but not allowed. */
export function offeredOptions(options, { request = null, secret = null, away = false } = {}) {
  if (!secret || !away) return options
  return options.filter((option) => !['allow', 'always'].includes(optionRole(option, request)))
}
