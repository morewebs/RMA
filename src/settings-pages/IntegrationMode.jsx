import IntegrationModeSection from '../IntegrationModeSection.jsx'
import { useConsole } from '../state/console.jsx'
import Page from './Page.jsx'

export default function IntegrationMode() {
  const { capabilities, setIntegrationMode } = useConsole()
  return (
    <Page
      id="integration-mode"
      title="Integration mode"
      lead="How much RMA adds to your Apps. Switching keeps your plugins, bots and chats."
      machine
    >
      <div data-stg="integration-mode-selector">
        <IntegrationModeSection
          capabilities={capabilities}
          setIntegrationMode={setIntegrationMode}
        />
      </div>
    </Page>
  )
}
