import { Chats, Plus } from '@phosphor-icons/react'
import { useConsole } from '../state/console.jsx'
import { activeSessions } from '../archive.js'
import { chatTitle } from '../shape.js'

export default function WorkspaceChats({ scope, onOpen, onNew, onDevices, onRetry }) {
  const { devices, sessions, sessionsAnswered, summariesError, chats, archived, missingSources } = useConsole()
  const devicesById = new Map((devices ?? []).map((device) => [device.id, device]))
  const rows = [...activeSessions(sessions, archived)].sort((a, b) => (b.updated_at ?? 0) - (a.updated_at ?? 0))
  const hasMachines = devicesById.size > 0 && [...devicesById.values()].some((device) => device.kind === 'machine')
  return <section className="rma-chats" aria-labelledby="rma-chats-title">
    <div className="rma-chats-head">
      <div>
        <h1 id="rma-chats-title">{scope ? 'Chats on this device' : 'All chats'}</h1>
        <p>{scope ? <span className="pv">{devicesById.get(scope)?.name}</span> : 'Recent chats across your linked computers.'}</p>
      </div>
      {hasMachines && <button type="button" onClick={onNew}><Plus size={16} aria-hidden="true" />New chat</button>}
    </div>
    {summariesError && <p role="alert" className="rma-chats-message">{summariesError} <button type="button" onClick={onRetry}>Try again</button></p>}
    {!sessionsAnswered && !summariesError && <p className="rma-chats-message" role="status">Loading chats...</p>}
    {rows.length > 0 && <ul className="rma-chats-list">{rows.map((row) => {
      const live = chats[row.id]
      const source = devicesById.get(row.executor)?.name
      const status = live?.status ?? row.status
      return <li key={row.id}>
        <button type="button" onClick={() => onOpen(row.id)}>
          <Chats size={17} aria-hidden="true" />
          <span className="rma-chats-name pv">{chatTitle({ title: live?.title ?? row.title })}</span>
          {status === 'running' && <span className="rma-chats-running">Running</span>}
          {!scope && source && <span className="rma-chats-device pv">{source}</span>}
        </button>
      </li>
    })}</ul>}
    {sessionsAnswered && !summariesError && !rows.length && <div className="rma-chats-message">
      <h2>{hasMachines ? missingSources ? 'No reachable chats' : 'No chats yet' : 'Link your first device'}</h2>
      <p>{hasMachines ? missingSources ? 'Bring a linked computer online to see its chats.' : 'Start a chat on a linked computer.' : 'Add a computer running RMA to start and pick up chats here.'}</p>
      {!hasMachines && <button type="button" onClick={onDevices}>Add a device</button>}
    </div>}
  </section>
}
