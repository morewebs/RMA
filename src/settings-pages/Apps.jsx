import { AppsManager } from '../HarnessManagerModal.jsx'
import IntegrationModeSection from '../IntegrationModeSection.jsx'
import { useConsole } from '../state/console.jsx'
import Toggle from '../Toggle.jsx'
import Page, { PageNote } from './Page.jsx'
import { usePrefs, useShell } from './shell.js'

/** `target` is the App a link or a search asked for: `{ id, nonce }`. */
export default function Apps({ target }) {
  const { web, compact, off, open } = useShell()
  const { machineId = null, capabilities, setIntegrationMode } = useConsole()
  const { prefs, setPref, note } = usePrefs()
  return (
    <Page id="harnesses" title="Apps" lead="The coding apps RMA can run, their accounts and what each has left.">
      <IntegrationModeSection capabilities={capabilities} setIntegrationMode={setIntegrationMode} />
      {!off('harnesses') && (
        <AppsManager
          embedded
          tiles={!compact}
          initialDeviceId={web ? machineId : null}
          initialHarnessId={target?.id ?? null}
          selectionNonce={target?.nonce ?? 0}
          web={web}
          onOpenModels={() => open('models')}
        />
      )}
      <div className="pn-list pn-list--tight">
        <div className="pn-row" data-stg="sign-in-pages">
          <div>
            <div className="pn-name">Open sign-in pages automatically</div>
            <div className="pn-detail">
              Adding an account opens your default browser. Off, you choose to open the page or copy its link.
            </div>
          </div>
          <Toggle
            checked={prefs.open_sign_in_pages}
            onChange={() => setPref({ open_sign_in_pages: !prefs.open_sign_in_pages })}
            label="Open sign-in pages automatically"
          />
        </div>
      </div>
      <PageNote>{note}</PageNote>
    </Page>
  )
}
