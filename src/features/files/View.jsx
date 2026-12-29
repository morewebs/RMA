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
import { roomAfter } from './ask-words.js'
import { onWanted, wantedFolder } from './open-files.js'
import { closest, samePath } from './paths.js'
import { useProjectFolders } from './use-projects.js'

export default function FilesView({ web = false, onStartChat }) {
  const { api: own, apiFor, cloud, devices, thisDevice, scopedMachine, machineId, addProject } = useConsole()
  const page = useContext(PageMachineContext)
  const phone = usePhoneLayout()
  // Null is the computer this console is connected to.
  const other = page?.scoped ? page.chosen.id : null
  const api = useMemo(() => (other ? apiFor(other) : own), [other, apiFor, own])
  const mine = scopedMachine ?? machineId ?? thisDevice ?? null
  const id = other ?? mine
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
  const request = wanted?.path && (wanted.machine ?? mine ?? 'here') === machine.key ? wanted : null
  // A chat works in a project's folder, so another folder becomes one. A chat
  // of no project is in the home folder already.
  const startIn = async (text, folder, home) => {
    let project = projects.find((each) => samePath(each.path, folder))
    if (!project && home && samePath(home, folder)) return onStartChat(text, { place: { machine: machine.id } })
    project ??= (await api.projects()).find(({ folders }) => folders.some((held) => samePath(held, folder)))
    project ??= await addProject([folder], { deviceId: machine.id })
    onStartChat(text, { place: { machine: machine.id, projectId: project.id, workspace: folder } })
  }
  // Inside a project the chat gets the whole project.
  const chatFolder = (folder) => closest(projects, folder)?.path ?? folder
  return (
    <FileManager key={machine.key} api={api} apiFor={apiFor} machine={machine} machines={machines} projects={projects} account={cloud?.account?.id ?? null}
      phone={phone} request={request} picker={page && (phone ? <MachinePicker className="pm-pick" picker="files-machine" machines={page.machines} machine={id} onMachine={page.onMachine} /> : <PageMachinePicker />)} here={here} hereApi={hasTauri && !isMobile ? own : null}
      workspaceOf={chatFolder} onAsk={(text, { folder, home }) => startIn(text + roomAfter(text), chatFolder(folder), home)} onNewChat={(folder, home) => startIn(null, folder, home)} />
  )
}
