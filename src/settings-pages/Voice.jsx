import { AppsManager } from '../HarnessManagerModal.jsx'
import Page from './Page.jsx'
import { useShell } from './shell.js'

export default function Voice({ machineId = null }) {
  const { web, off } = useShell()
  return (
    <Page id="voice" title="Voice" lead="Which models write down what you say and read aloud, for plugins like Dictation." machine>
      {!off('voice') && <AppsManager embedded initialTab="voice" initialDeviceId={machineId} web={web} />}
    </Page>
  )
}
