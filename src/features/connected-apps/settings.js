import { row } from '../settings-registry.js'

export const sections = [
  { id: 'connected-apps', label: 'Connected apps', group: 'connected-apps', phone: true },
]

export const rows = [
  row('connected-apps-list', 'connected-apps', 'Apps that use RMA', 'What each app may do, and the ones waiting for your answer.', [
    'rma-mcp', 'mcp', 'permissions', 'allow', 'authorize', 'refuse', 'remove', 'access', 'outside agent', 'bypass',
  ]),
]

export const blurbs = {
  'connected-apps': 'Apps on your computers that use RMA through rma-mcp. A new one can do nothing until you allow it.',
}
