// Remote machine scope for Mobile (Android): Android runs an embedded daemon
// with no local coding Apps, while Cloud connects it to the user's computers.
// Wrapping machine-owned views (Plugins, Automations, Bots, Skills, Issues,
// Settings) in this scope points `useConsole()` at the selected online machine
// over the encrypted peer link, while forwarding Cloud account, sessions, and
// chats from the local embedded daemon. When `allowLocal` is set (Plugins),
// the user can also pick "This phone" to manage local Global JS plugins.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { CaretDown } from '@phosphor-icons/react'
import PickerMenu from './PickerMenu.jsx'
import { ConsoleContext, useConsole } from './state/console.jsx'
import { PluginProvider } from './plugins-host.jsx'
import PluginSettings from './PluginSettings.jsx'
import { machinePickerItems, resolveScopeMachine } from './cloud.js'
import { rememberCatalog } from './plugin-updates.js'
import { errorCopy } from './error-copy.js'
import { useScopedConnections } from './models/use-connections.js'
import './mobile-machine-scope.css'

const NO_PLUGINS = { builtin: [], installed: [], found: [], global_pending: [] }
const EMPTY_CATALOG = { entries: [] }

export function MobileMachineBar({
  devices = [],
  thisDevice = null,
  selectedId = null,
  onSelect = null,
  allowLocal = false,
  localLabel = 'This phone',
  inline = false,
}) {
  const [opener, setOpener] = useState(null)
  const machines = useMemo(
    () => machinePickerItems(devices, thisDevice, { phone: true }).filter((m) => m.id),
    [devices, thisDevice],
  )
  if (!allowLocal && machines.length <= 1) return null
  const items = [
    ...(allowLocal ? [{ id: 'local', name: localLabel, online: true }] : []),
    ...machines.map((m) => ({ id: m.id, name: m.name, online: m.online, veiled: true })),
  ]
  const chosen = items.find((item) => item.id === selectedId)
  const dot = (item) => <span className={`mm-scope-dot${item.online ? ' online' : ''}`} aria-hidden="true" />
  return (
    <div className={`mm-scope-bar${inline ? ' mm-scope-bar--inline' : ''}`} role="region" aria-label="Target machine">
      <button type="button" className="mm-scope-pick" data-picker="scope-machine" aria-haspopup="listbox"
        aria-expanded={Boolean(opener)} onClick={(event) => setOpener(opener ? null : event.currentTarget)}>
        {chosen && dot(chosen)}
        <span className={chosen?.veiled ? 'pv' : undefined}>{chosen?.name ?? 'Choose a machine'}</span>
        <CaretDown size={12} aria-hidden="true" />
      </button>
      {opener && (
        <PickerMenu label="Machine" portal hideSearch={items.length < 8} groups={null} opener={opener}
          items={items.map(({ online, ...item }) => ({ ...item, detail: online ? 'Online' : 'Offline' }))}
          renderIcon={(item) => dot(items.find((one) => one.id === item.id))}
          selectedId={selectedId}
          onChoose={(id) => { setOpener(null); onSelect?.(id) }}
          onClose={() => setOpener(null)} />
      )}
    </div>
  )
}

export function scopeRemoteApi(base, targetId, apiFor) {
  if (!base || typeof base !== 'object') return base
  const scoped = Object.create(Object.getPrototypeOf(base))
  Object.assign(scoped, base)
  scoped.device = (id) => (id && id !== targetId ? apiFor(id) : scoped)
  return scoped
}

export function RemoteMachineProvider({ targetId, withPlugins, children }) {
  const parent = useConsole()
  const {
    apiFor: parentApiFor,
    addProject: parentAddProject,
    removeProject: parentRemoveProject,
    modelsFor: parentModelsFor,
    refreshModels: parentRefreshModels,
    endpointsFor: parentEndpointsFor,
    refreshEndpoints: parentRefreshEndpoints,
    endpointModelsFor: parentEndpointModelsFor,
    installHarness: parentInstallHarness,
    updateHarness: parentUpdateHarness,
    checkAppUpdates: parentCheckAppUpdates,
    signIn: parentSignIn,
    feedSignIn: parentFeedSignIn,
    stopSignIn: parentStopSignIn,
    capabilitiesFor: parentCapabilitiesFor,
  } = parent

  const remoteApi = useMemo(
    () => scopeRemoteApi(parentApiFor(targetId), targetId, parentApiFor),
    [parentApiFor, targetId],
  )

  const [capabilities, setCapabilities] = useState(null)
  const [projects, setProjects] = useState([])
  const [projectsAnswered, setProjectsAnswered] = useState(false)
  const [plugins, setPlugins] = useState(NO_PLUGINS)
  const [marketplaces, setMarketplaces] = useState([])
  const [catalog, setCatalog] = useState(EMPTY_CATALOG)
  const [pluginCatalogPending, setPluginCatalogPending] = useState(false)
  const [pluginsError, setPluginsError] = useState(null)
  const [marketplacesError, setMarketplacesError] = useState(null)
  const [mcpServers, setMcpServers] = useState([])
  const [mcpServersAnswered, setMcpServersAnswered] = useState(false)
  const [automations, setAutomations] = useState([])
  const [automationsAnswered, setAutomationsAnswered] = useState(false)
  const [automationsError, setAutomationsError] = useState(false)
  const [machines, setMachines] = useState([])
  const [machinesAnswered, setMachinesAnswered] = useState(false)
  const mounted = useRef(true)

  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
    }
  }, [])

  const refreshCapabilities = useCallback(async () => {
    try {
      const caps = await remoteApi.capabilities()
      if (mounted.current && caps) setCapabilities(caps)
    } catch {
      /* transient peer error */
    }
  }, [remoteApi])

  const refreshProjects = useCallback(async () => {
    try {
      const list = (await remoteApi.projects()) ?? []
      if (mounted.current) {
        setProjects(list)
        setProjectsAnswered(true)
      }
    } catch {
      /* keep last good list */
    }
  }, [remoteApi])

  // The installed list and the catalog's view of it (installed, update) move
  // together, so an applied update or a removal leaves the badges too.
  const refreshPlugins = useCallback(async () => {
    try {
      const [data, catalogList] = await Promise.all([remoteApi.plugins(), remoteApi.marketplaceCatalog()])
      if (mounted.current) {
        setPlugins(data ?? NO_PLUGINS)
        setCatalog(catalogList ?? EMPTY_CATALOG)
        setPluginsError(null)
      }
    } catch (err) {
      if (mounted.current) setPluginsError(errorCopy(err))
    }
  }, [remoteApi])

  const refreshMarketplaces = useCallback(async () => {
    try {
      const [marketList, catalogList] = await Promise.all([
        remoteApi.marketplaces(),
        remoteApi.marketplaceCatalog(),
      ])
      if (mounted.current) {
        setMarketplaces(marketList ?? [])
        setCatalog(catalogList ?? EMPTY_CATALOG)
        setMarketplacesError(null)
      }
    } catch (err) {
      if (mounted.current) setMarketplacesError(errorCopy(err))
    }
  }, [remoteApi])

  // The badges outside this scope count from what was read here.
  useEffect(() => {
    if (catalog !== EMPTY_CATALOG) rememberCatalog(targetId, catalog)
  }, [targetId, catalog])

  const refreshMcpServers = useCallback(async () => {
    try {
      const list = (await remoteApi.mcpServers()) ?? []
      if (mounted.current) {
        setMcpServers(list)
        setMcpServersAnswered(true)
      }
    } catch {
      /* keep last good list */
    }
  }, [remoteApi])

  const refreshAutomations = useCallback(async () => {
    try {
      const list = (await remoteApi.automations()) ?? []
      if (mounted.current) {
        setAutomations(list)
        setAutomationsAnswered(true)
        setAutomationsError(false)
      }
    } catch {
      if (mounted.current) setAutomationsError(true)
    }
  }, [remoteApi])

  const refreshMachines = useCallback(async () => {
    try {
      const list = (await remoteApi.machines()) ?? []
      if (mounted.current) {
        setMachines(list)
        setMachinesAnswered(true)
      }
    } catch {
      /* keep last good list */
    }
  }, [remoteApi])

  useEffect(() => {
    let active = true
    setCapabilities(null)
    setProjects([])
    setProjectsAnswered(false)
    setPlugins(NO_PLUGINS)
    setMarketplaces([])
    setCatalog(EMPTY_CATALOG)
    setPluginsError(null)
    setMarketplacesError(null)
    setMcpServers([])
    setMcpServersAnswered(false)
    setAutomations([])
    setAutomationsAnswered(false)
    setAutomationsError(false)
    setMachines([])
    setMachinesAnswered(false)
    setPluginCatalogPending(true)
    Promise.all([
      refreshCapabilities(),
      refreshProjects(),
      refreshPlugins(),
      refreshMarketplaces(),
      refreshMcpServers(),
      refreshAutomations(),
      refreshMachines(),
    ]).finally(() => {
      if (active) setPluginCatalogPending(false)
    })
    return () => {
      active = false
    }
  }, [
    targetId,
    refreshCapabilities,
    refreshProjects,
    refreshPlugins,
    refreshMarketplaces,
    refreshMcpServers,
    refreshAutomations,
    refreshMachines,
  ])

  const stagePlugin = useCallback((source) => remoteApi.stagePlugin(source), [remoteApi])
  const cancelStagedPlugin = useCallback((stageId) => remoteApi.cancelStagedPlugin(stageId), [remoteApi])
  const installStagedPlugin = useCallback(
    async (stageId, where) => {
      const reply = await remoteApi.installStagedPlugin(stageId, where)
      await Promise.all([refreshPlugins(), refreshCapabilities()])
      return reply
    },
    [remoteApi, refreshPlugins, refreshCapabilities],
  )
  const setPluginEnabled = useCallback(
    async (id, enabled) => {
      await remoteApi.setPluginEnabled(id, enabled)
      await Promise.all([refreshPlugins(), refreshCapabilities()])
    },
    [remoteApi, refreshPlugins, refreshCapabilities],
  )
  const removePlugin = useCallback(
    async (id) => {
      await remoteApi.removePlugin(id)
      await Promise.all([refreshPlugins(), refreshCapabilities()])
    },
    [remoteApi, refreshPlugins, refreshCapabilities],
  )

  const addMarketplace = useCallback(
    async (source) => {
      const reply = await remoteApi.addMarketplace(source)
      await refreshMarketplaces()
      return reply
    },
    [remoteApi, refreshMarketplaces],
  )
  const refreshMarketplace = useCallback(
    async (name) => {
      const reply = await remoteApi.refreshMarketplace(name)
      await refreshMarketplaces()
      return reply
    },
    [remoteApi, refreshMarketplaces],
  )
  const setMarketplaceEnabled = useCallback(
    async (name, enabled) => {
      await remoteApi.setMarketplaceEnabled(name, enabled)
      await refreshMarketplaces()
    },
    [remoteApi, refreshMarketplaces],
  )
  const removeMarketplace = useCallback(
    async (name) => {
      await remoteApi.removeMarketplace(name)
      await refreshMarketplaces()
    },
    [remoteApi, refreshMarketplaces],
  )

  const addMcpServer = useCallback(
    async (machineId, entry) => {
      const added = await remoteApi.addMcpServer(machineId, entry)
      await refreshMcpServers()
      return added
    },
    [remoteApi, refreshMcpServers],
  )
  const removeMcpServer = useCallback(
    async (id) => {
      await remoteApi.removeMcpServer(id)
      await refreshMcpServers()
    },
    [remoteApi, refreshMcpServers],
  )
  const setMcpServerEnabled = useCallback(
    async (id, enabled) => {
      await remoteApi.setMcpServerEnabled(id, enabled)
      await refreshMcpServers()
    },
    [remoteApi, refreshMcpServers],
  )
  const acknowledgeMcpServerKey = useCallback(
    async (id) => {
      await remoteApi.acknowledgeMcpServerKey(id)
      await refreshMcpServers()
    },
    [remoteApi, refreshMcpServers],
  )

  const saveAutomation = useCallback(
    async (rule) => {
      const saved = await remoteApi.saveRule(rule)
      await refreshAutomations()
      return saved
    },
    [remoteApi, refreshAutomations],
  )
  const removeAutomation = useCallback(
    async (ruleId) => {
      await remoteApi.removeRule(ruleId)
      await refreshAutomations()
    },
    [remoteApi, refreshAutomations],
  )
  const enableAutomation = useCallback(
    async (ruleId, enabled) => {
      await remoteApi.setRuleEnabled(ruleId, enabled)
      await refreshAutomations()
    },
    [remoteApi, refreshAutomations],
  )
  const runAutomation = useCallback(
    async (ruleId) => {
      const session = await remoteApi.runRule(ruleId)
      await refreshAutomations()
      return session
    },
    [remoteApi, refreshAutomations],
  )

  const addProject = useCallback(
    async (folders, { deviceId = null } = {}) => {
      const project = await parentAddProject(folders, { deviceId: deviceId ?? targetId })
      await refreshProjects()
      return project
    },
    [parentAddProject, targetId, refreshProjects],
  )
  const removeProject = useCallback(
    async (projectId, deviceId = null) => {
      await parentRemoveProject(projectId, deviceId ?? targetId)
      await refreshProjects()
    },
    [parentRemoveProject, targetId, refreshProjects],
  )

  const modelsFor = useCallback(
    (harnessId, deviceId = null) => parentModelsFor(harnessId, deviceId ?? targetId),
    [parentModelsFor, targetId],
  )
  const refreshModels = useCallback(
    (harnessId, deviceId = null) => parentRefreshModels(harnessId, deviceId ?? targetId),
    [parentRefreshModels, targetId],
  )
  const endpointsFor = useCallback(
    (harnessId, deviceId = null) => parentEndpointsFor(harnessId, deviceId ?? targetId),
    [parentEndpointsFor, targetId],
  )
  const refreshEndpoints = useCallback(
    (harnessId, deviceId = null) => parentRefreshEndpoints(harnessId, deviceId ?? targetId),
    [parentRefreshEndpoints, targetId],
  )
  const endpointModelsFor = useCallback(
    (endpointId, deviceId = null) => parentEndpointModelsFor(endpointId, deviceId ?? targetId),
    [parentEndpointModelsFor, targetId],
  )
  const scopedConnections = useScopedConnections(parent, targetId)
  const createMachine = useCallback(
    async (name, platform) => {
      const machine = await remoteApi.createMachine({ name, platform })
      await refreshMachines()
      return machine
    },
    [remoteApi, refreshMachines],
  )
  const removeMachine = useCallback(
    async (machineId) => {
      await remoteApi.removeMachine(machineId)
      await refreshMachines()
    },
    [remoteApi, refreshMachines],
  )
  const installHarness = useCallback(
    async (machineId, harnessId, { deviceId = null, ...options } = {}) => {
      await parentInstallHarness(machineId, harnessId, { ...options, deviceId: deviceId ?? targetId })
      await Promise.all([refreshMachines(), refreshCapabilities()])
    },
    [parentInstallHarness, targetId, refreshMachines, refreshCapabilities],
  )
  const updateHarness = useCallback(
    async (machineId, harnessId, { deviceId = null } = {}) => {
      await parentUpdateHarness(machineId, harnessId, { deviceId: deviceId ?? targetId })
      await Promise.all([refreshMachines(), refreshCapabilities()])
    },
    [parentUpdateHarness, targetId, refreshMachines, refreshCapabilities],
  )
  const checkAppUpdates = useCallback(
    async (deviceId = null) => {
      const target = deviceId ?? targetId
      const reply = parentCheckAppUpdates
        ? await parentCheckAppUpdates(target)
        : await remoteApi.device(target === targetId ? null : target).checkAppUpdates()
      await refreshCapabilities()
      return reply
    },
    [parentCheckAppUpdates, remoteApi, targetId, refreshCapabilities],
  )
  const signIn = useCallback(
    (harnessId, { onBeat, deviceId = null } = {}) => {
      const target = deviceId ?? targetId
      const task = parentSignIn(harnessId, { onBeat, deviceId: target })
      if (task?.done?.then) {
        task.done.then(
          () => refreshCapabilities(),
          () => refreshCapabilities(),
        )
      }
      return task
    },
    [parentSignIn, targetId, refreshCapabilities],
  )
  const feedSignIn = useCallback(
    (harnessId, text, deviceId = null) => parentFeedSignIn(harnessId, text, deviceId ?? targetId),
    [parentFeedSignIn, targetId],
  )
  const stopSignIn = useCallback(
    (harnessId, deviceId = null) => parentStopSignIn(harnessId, deviceId ?? targetId),
    [parentStopSignIn, targetId],
  )
  const capabilitiesFor = useCallback(
    async (deviceId = null) => {
      if (!deviceId || deviceId === targetId) return capabilities ?? parentCapabilitiesFor(targetId)
      return parentCapabilitiesFor(deviceId)
    },
    [capabilities, parentCapabilitiesFor, targetId],
  )
  const apiFor = useCallback(
    (deviceId = null) => (!deviceId || deviceId === targetId ? remoteApi : parentApiFor(deviceId)),
    [parentApiFor, remoteApi, targetId],
  )

  const value = useMemo(
    () => ({
      ...parent,
      api: remoteApi,
      apiFor,
      machineId: targetId,
      scopedMachine: targetId,
      capabilities,
      capabilitiesFor,
      projects,
      projectsAnswered,
      plugins,
      marketplaces,
      catalog,
      pluginCatalogPending,
      pluginsError,
      marketplacesError,
      refreshPlugins,
      refreshMarketplaces,
      stagePlugin,
      installStagedPlugin,
      cancelStagedPlugin,
      setPluginEnabled,
      removePlugin,
      addMarketplace,
      refreshMarketplace,
      setMarketplaceEnabled,
      removeMarketplace,
      mcpServers,
      mcpServersAnswered,
      addMcpServer,
      removeMcpServer,
      setMcpServerEnabled,
      acknowledgeMcpServerKey,
      automations,
      automationsAnswered,
      automationsError,
      saveAutomation,
      removeAutomation,
      enableAutomation,
      runAutomation,
      machines,
      machinesAnswered,
      createMachine,
      removeMachine,
      installHarness,
      updateHarness,
      checkAppUpdates,
      signIn,
      feedSignIn,
      stopSignIn,
      addProject,
      removeProject,
      modelsFor,
      refreshModels,
      endpointsFor,
      refreshEndpoints,
      endpointModelsFor,
      ...scopedConnections,
    }),
    [
      parent,
      remoteApi,
      apiFor,
      targetId,
      capabilities,
      capabilitiesFor,
      projects,
      projectsAnswered,
      plugins,
      marketplaces,
      catalog,
      pluginCatalogPending,
      pluginsError,
      marketplacesError,
      refreshPlugins,
      refreshMarketplaces,
      stagePlugin,
      installStagedPlugin,
      cancelStagedPlugin,
      setPluginEnabled,
      removePlugin,
      addMarketplace,
      refreshMarketplace,
      setMarketplaceEnabled,
      removeMarketplace,
      mcpServers,
      mcpServersAnswered,
      addMcpServer,
      removeMcpServer,
      setMcpServerEnabled,
      acknowledgeMcpServerKey,
      automations,
      automationsAnswered,
      automationsError,
      saveAutomation,
      removeAutomation,
      enableAutomation,
      runAutomation,
      machines,
      machinesAnswered,
      createMachine,
      removeMachine,
      installHarness,
      updateHarness,
      checkAppUpdates,
      signIn,
      feedSignIn,
      stopSignIn,
      addProject,
      removeProject,
      modelsFor,
      refreshModels,
      endpointsFor,
      refreshEndpoints,
      endpointModelsFor,
      scopedConnections,
    ],
  )

  return (
    <ConsoleContext.Provider value={value}>
      {withPlugins ? <PluginProvider>{children}</PluginProvider> : children}
    </ConsoleContext.Provider>
  )
}

export default function MobileMachineScope({
  machineId = null,
  onSelectMachine = null,
  allowLocal = false,
  withPlugins = false,
  hideBar = false,
  children,
}) {
  const { devices, thisDevice } = useConsole()
  const machines = useMemo(
    () => machinePickerItems(devices, thisDevice, { phone: true }).filter((m) => m.id),
    [devices, thisDevice],
  )
  const resolved = resolveScopeMachine(machines, machineId, allowLocal)

  const selectedMachine = machines.find((m) => m.id === resolved) ?? null
  const bar = !hideBar ? (
    <MobileMachineBar
      devices={devices}
      thisDevice={thisDevice}
      selectedId={resolved}
      onSelect={onSelectMachine}
      allowLocal={allowLocal}
    />
  ) : null

  if (!resolved) {
    return (
      <div className="mm-scope">
        {bar}
        <div className="mm-scope-empty">
          <h2>No computer connected</h2>
          <p>Open RMA on one of your computers to manage its plugins, automations, bots, skills, and settings from your phone.</p>
        </div>
      </div>
    )
  }

  if (resolved === 'local') {
    return (
      <div className="mm-scope">
        {bar}
        {children}
      </div>
    )
  }

  if (selectedMachine && !selectedMachine.online && !hideBar) {
    return (
      <div className="mm-scope">
        {bar}
        <div className="mm-scope-empty">
          <h2><span className="pv">{selectedMachine.name}</span> is offline</h2>
          <p>Open RMA on that computer or choose another online machine above.</p>
        </div>
      </div>
    )
  }

  return (
    <div className="mm-scope">
      {bar}
      <RemoteMachineProvider key={resolved} targetId={resolved} withPlugins={withPlugins}>
        {children}
      </RemoteMachineProvider>
    </div>
  )
}

export function MobilePluginSettings({ machineId = null, onSelectMachine = null, onBrowse = null }) {
  const { devices, thisDevice } = useConsole()
  const machines = useMemo(
    () => machinePickerItems(devices, thisDevice, { phone: true }).filter((m) => m.id),
    [devices, thisDevice],
  )
  const resolved = machineId === 'local'
    ? 'local'
    : machines.some((m) => m.id === machineId)
      ? machineId
      : (machines.find((m) => m.online)?.id ?? 'local')

  return (
    <>
      <MobileMachineBar
        devices={devices}
        thisDevice={thisDevice}
        selectedId={resolved}
        onSelect={onSelectMachine}
        allowLocal
        inline
      />
      {resolved === 'local' ? (
        <PluginSettings onBrowse={onBrowse} />
      ) : (
        <RemoteMachineProvider key={resolved} targetId={resolved} withPlugins>
          <PluginSettings onBrowse={onBrowse} />
        </RemoteMachineProvider>
      )}
    </>
  )
}
