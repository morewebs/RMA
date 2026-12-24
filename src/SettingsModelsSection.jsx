// Settings > Models and Settings > Voice: the pages themselves, not a list
// that points somewhere else. Both read the same connections; Models has the
// ones Apps chat with, Voice the ones plugins listen and speak with.

import { AppsManager } from './HarnessManagerModal.jsx'

const PAGES = [
  { id: 'models', title: 'Models' },
  { id: 'voice', title: 'Voice' },
]

/**
 * `active` is the section on screen, or null while search results cover it.
 * `onUseModel({ harness, model, source })` starts a chat; null where the
 * console cannot start one on this computer.
 */
export default function SettingsModelsSection({ active, web = false, machineId = null, headerSlot = null, onSection, onUseModel = null }) {
  return PAGES.map(({ id, title }) => (
    <section key={id} className="stg-section" id={`stg-${id}`} aria-labelledby={`stg-title-${id}`} data-stg={id} hidden={active !== id}>
      <header className="stg-head">
        <h2 className="stg-title" id={`stg-title-${id}`}>{title}</h2>
      </header>
      {headerSlot}
      {active === id && (
        <AppsManager
          embedded
          initialTab={id}
          initialDeviceId={machineId}
          web={web}
          onTab={onSection}
          onUseModel={onUseModel}
        />
      )}
    </section>
  ))
}
