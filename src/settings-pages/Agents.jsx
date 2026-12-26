import AgentsSection from '../AgentsSection.jsx'
import Page from './Page.jsx'
import { useShell } from './shell.js'

export default function Agents() {
  const { embedded, off } = useShell()
  return (
    <Page id="agents" title="Worker chats" lead="A chat can start other chats to do parts of its work. Choose whether it may, and how.">
      {(!embedded || !off('agents')) && <AgentsSection />}
    </Page>
  )
}
