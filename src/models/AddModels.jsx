// "Add models" as the model menus open it: the one dialog, over the chat, with
// no manager window behind it. Only this computer's own list can grow here.

import { useMemo } from 'react'
import { useConsole } from '../state/console.jsx'
import ConnectModels, { chatGptHere } from './ConnectModels.jsx'

/** `onAdded(connection)` runs once it is saved and in the shared list. */
export default function AddModels({ web = false, onAdded, onClose }) {
  const { apiFor, capabilities, connectionsState, refreshConnections, applyConnection } = useConsole()
  const api = useMemo(() => apiFor(null), [apiFor])
  return (
    <ConnectModels
      api={api}
      web={web}
      connections={connectionsState(null).connections}
      chatgpt={chatGptHere(capabilities?.harnesses ?? null, { here: true, web })}
      refreshConnections={refreshConnections}
      onSaved={(connection) => {
        applyConnection(null, connection)
        onAdded(connection)
      }}
      onClose={onClose}
    />
  )
}
