// Settings > Models: the page itself, not a list that points somewhere else.

import { AppsManager } from './HarnessManagerModal.jsx'
import Page from './settings-pages/Page.jsx'
import { useShell } from './settings-pages/shell.js'

/**
 * `onUseModel({ harness, model, source })` starts a chat; null where the
 * console cannot start one on this computer.
 */
export default function SettingsModelsSection({ machineId = null, onUseModel = null }) {
  const { web, off } = useShell()
  return (
    <Page id="models" title="Models" lead="What your Apps run on, the models you add yourself, and the ones that listen and read aloud.">
      {!off('models') && (
        <AppsManager
          embedded
          initialTab="models"
          initialDeviceId={machineId}
          web={web}
          onUseModel={onUseModel}
        />
      )}
    </Page>
  )
}
