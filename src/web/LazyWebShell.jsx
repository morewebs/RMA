import { lazy } from 'react'

let workspace
const loadWorkspace = () => (workspace ??= import('./WebShell.jsx'))

// Signed-out visitors do not need the workspace. Returning and paired users
// can fetch it while their browser opens the relay, not after it answers.
export function preloadWebShell() {
  void loadWorkspace().catch(() => {})
}

export default lazy(loadWorkspace)
