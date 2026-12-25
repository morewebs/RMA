import AgentsSection from '../AgentsSection.jsx'
import Page from './Page.jsx'
import { useShell } from './shell.js'

export default function Agents() {
  const { embedded, off } = useShell()
  return (
    <Page id="agents" title="Agent delegation" lead="What a chat's agent may do with worker chats of its own." machine>
      {(!embedded || !off('agents')) && <AgentsSection />}
    </Page>
  )
}
