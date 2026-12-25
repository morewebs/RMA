// Settings > Models: the page itself, not a list that points somewhere else.

import { AppsManager } from './HarnessManagerModal.jsx'

/**
 * `shown` is false while another section, or a search, is on screen.
 * `onUseModel({ harness, model, source })` starts a chat; null where the
 * console cannot start one on this computer.
 */
export default function SettingsModelsSection({ shown, web = false, machineId = null, headerSlot = null, onUseModel = null }) {
  return (
    <section className="stg-section" id="stg-models" aria-labelledby="stg-title-models" data-stg="models" hidden={!shown}>
      <header className="stg-head">
        <h2 className="stg-title" id="stg-title-models">Models</h2>
        <p className="stg-lead">What your Apps run on, and the models you add yourself.</p>
      </header>
      {headerSlot}
      {shown && (
        <AppsManager
          embedded
          initialTab="models"
          initialDeviceId={machineId}
          web={web}
          onUseModel={onUseModel}
        />
      )}
    </section>
  )
}
