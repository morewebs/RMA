// The Files page: the files of the machine its heading names.

import { useContext, useMemo, useSyncExternalStore } from 'react'
import { machinePickerItems } from '../../cloud.js'
import { hasTauri } from '../../pick-folder.js'
import { usePhoneLayout } from '../../phone-layout.js'
import { PageMachineContext } from '../../page-machine.js'
import MachinePicker from '../../MachinePicker.jsx'
import { PageMachinePicker } from '../../PageMachine.jsx'
import { isMobile } from '../../platform.js'
import { useConsole } from '../../state/console.jsx'
import FileManager from './FileManager.jsx'
import { onWanted, wantedFolder } from './open-files.js'
import { isInside } from './paths.js'
import { useProjectFolders } from './use-projects.js'

export default function FilesView({ web = false, onStartChat }) {
  const { api: own, apiFor, cloud, devices, thisDevice, scopedMachine, machineId } = useConsole()
  const page = useContext(PageMachineContext)
  const phone = usePhoneLayout()
  // Null is the computer this console is connected to.
  const other = page?.scoped ? page.chosen.id : null
  const api = useMemo(() => (other ? apiFor(other) : own), [other, apiFor, own])
  const id = other ?? scopedMachine ?? machineId ?? thisDevice ?? null
  const device = (devices ?? []).find((each) => each.id === id)
  const here = !web && !isMobile && !other
  const online = here || (device ? Boolean(device.online) : true)
  const machine = { id: here ? null : id, key: id ?? 'here', name: here ? 'this computer' : device?.name ?? page?.chosen.name ?? 'This machine', online }
  const machines = useMemo(
    () => machinePickerItems(devices, thisDevice, { phone: web || isMobile }).map((each) => ({ ...each, key: each.id ?? thisDevice ?? 'here' })),
    [devices, thisDevice, web],
  )
  const projects = useProjectFolders(api, machine.key, online)
  const wanted = useSyncExternalStore(onWanted, wantedFolder)
  const request = wanted?.path && (wanted.machine ?? thisDevice ?? 'here') === machine.key ? wanted : null
  const newChat = (folder) => {
    const project = projects.find((each) => isInside(each.path, folder) && isInside(folder, each.path))
    return { place: { machine: machine.id, ...(project ? { projectId: project.id } : {}), workspace: folder } }
  }
  const startChat = (text, folder) => {
    // Inside a project the chat gets the whole project.
    const project = projects.filter((each) => isInside(each.path, folder)).sort((a, b) => b.path.length - a.path.length)[0]
    onStartChat(text, newChat(project?.path ?? folder))
  }
  return (
    <FileManager key={machine.key} api={api} apiFor={apiFor} machine={machine} machines={machines} projects={projects} account={cloud?.account?.id ?? null}
      phone={phone} request={request} picker={page && (phone ? <MachinePicker className="pm-pick" picker="files-machine" machines={page.machines} machine={id} onMachine={page.onMachine} /> : <PageMachinePicker />)} here={here} hereApi={hasTauri && !isMobile ? own : null}
      onAsk={(text, { folder }) => startChat(text, folder)} onNewChat={(folder) => onStartChat(null, newChat(folder))} />
  )
}
