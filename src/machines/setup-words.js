// What installing over SSH says, and the addresses it takes. Pure.

const PROBLEMS = {
  password: 'It asks for a password, so RMA cannot sign in',
  refused: 'It refused your SSH key',
  unreachable: 'It did not answer',
  unsupported: 'RMA does not run on this system',
  sudo: 'It needs an administrator once',
  not_running: 'RMA is installed, but it did not start',
  key_changed: 'Its SSH key is not the one you saw before',
}

/** What a run says about itself, and whether the pasted command is the way out. */
export function runLine(run) {
  switch (run.state) {
    case 'connecting': return { tone: 'quiet', text: 'Connecting' }
    case 'confirm_host': return { tone: 'attention', text: `First connection to ${run.host}. Is this its key?` }
    case 'installing': return { tone: 'quiet', text: 'Installing RMA' }
    case 'joining': return { tone: 'quiet', text: 'Waiting for it to come online' }
    case 'apps': return { tone: 'quiet', text: run.app ? `Installing ${run.app}` : 'Installing Apps' }
    case 'ready': return { tone: 'good', text: 'Ready' }
    default: return {
      tone: 'bad',
      text: PROBLEMS[run.problem] ?? (run.message || 'It could not be set up'),
      paste: ['password', 'refused', 'sudo', 'unreachable'].includes(run.problem),
      retry: !['unsupported', 'key_changed'].includes(run.problem),
    }
  }
}

/** An address a person typed, or null for one SSH would not take as a host. */
export function readAddress(value) {
  const said = value.trim().replace(/^ssh\s+/, '')
  return /^[A-Za-z0-9_\[][^\s'"`$;&|<>\\]*$/.test(said) ? said : null
}
