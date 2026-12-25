import { StrictMode, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { mockIPC, mockWindows } from '@tauri-apps/api/mocks'
import '../../src/base.css'
import '../../src/apps-manager.css'

const calls = { opens: [], copies: [], starts: 0, inputs: [], stops: 0, methods: [], accounts: [], created: [] }
const web = new URLSearchParams(location.search).has('web')
const fixture = { calls, beat: null, blocked: false, copyBlocked: false, setApp: null }
window.fixture = fixture
if (web) {
  window.open = () => fixture.blocked ? null : {
    location: { replace: (url) => calls.opens.push(url) },
  }
} else {
  mockWindows('main')
  mockIPC((cmd, args) => {
    if (cmd !== 'browser_open_external') throw new Error('Unexpected command: ' + cmd)
    if (fixture.blocked) throw new Error('No browser available')
    calls.opens.push(args.url)
  })
}
Object.defineProperty(navigator, 'clipboard', { configurable: true, value: {
  writeText: async (value) => {
    if (fixture.copyBlocked) throw new Error('Clipboard unavailable')
    calls.copies.push(value)
  },
} })

const { ConsoleContext } = await import('../../src/state/console.jsx')
const { default: SignInModal } = await import('../../src/SignInModal.jsx')
const run = (onBeat, managed = false, method = null) => {
  calls.starts++
  calls.methods.push(method)
  fixture.beat = (view) => onBeat(managed ? { run_id: 'fixture', ...view } : view)
}
let managedView = { run_id: 'fixture', running: true, lines: [] }
const context = {
  thisDevice: 'local',
  signIn: (_id, { onBeat, method }) => {
    run(onBeat, false, method)
    return { cancel() {}, promise: Promise.resolve() }
  },
  feedSignIn: async (_id, value) => calls.inputs.push(value),
  stopSignIn: async () => calls.stops++,
  apiFor: () => ({
    createAppAccount: async (appId, label) => {
      calls.created.push({ appId, label })
      return { id: 'new-plan-account', label }
    },
    startAppAccountSignIn: async (appId, accountId, { method }) => {
      calls.accounts.push({ appId, accountId })
      run((view) => { managedView = view }, true, method)
      return { ...managedView, method }
    },
    appAccountSignInView: async () => managedView,
    stopAppAccountSignIn: async () => calls.stops++,
  }),
}

function Fixture() {
  const [app, setApp] = useState(null)
  fixture.setApp = setApp
  return (
    <ConsoleContext.Provider value={context}>
      {app && <SignInModal key={app.id} harnessId={app.id} accountId={app.accountId}
        app={app.row ?? (app.allowNamedAccounts ? { id: 'codex', app_accounts_supported: true } : null)} authKind={app.authKind} newAccount={app.newAccount}
        signInMethods={app.signInMethods} deviceId={app.deviceId} web={web} onDone={() => setApp(null)} />}
    </ConsoleContext.Provider>
  )
}
createRoot(document.getElementById('root')).render(<StrictMode><Fixture /></StrictMode>)
