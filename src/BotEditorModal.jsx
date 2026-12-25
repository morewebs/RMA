// New bots start with a name and instructions. Existing bots open the full editor.

import { useEffect, useMemo, useRef, useState } from 'react'
import {
  ArrowCounterClockwise,
  Brain,
  CaretDown,
  Check,
  FileText,
  FolderOpen,
  Globe,
  Key,
  Lock,
  SquaresFour,
  Plugs,
  Plus,
  PencilSimple,
  ShieldCheck,
  TrashSimple,
  UploadSimple,
  Warning,
  X,
} from '@phosphor-icons/react'
import BotFace from './BotFace.jsx'
import BotSchedule from './BotSchedule.jsx'
import { AUTO_SCHEDULE, hasCronInput } from './bot-schedule.js'
import { BOT_FACES, botFace, faceAvatar, isFaceAvatar } from './bot-faces.js'
import PickerMenu from './PickerMenu.jsx'
import Toggle from './Toggle.jsx'
import { HarnessMark } from './brand-marks.jsx'
import {
  AGUI_FRAMEWORK_PRESETS,
  CONNECTOR_SPECS,
  IMPORT_LAYOUT_LABELS,
  MEMORY_MODES,
  PERMISSION_MODES,
  SCHEMA_VERSION,
  aclOwnerHint,
  addOwnerIdentity,
  aguiFrameworkLabel,
  checkBotAccess,
  cleanConnector,
  connectorLabel,
  connectorSpec,
  createConnectorAcl,
  formatBytes,
  listMemorySnapshots,
  normalizeBackend,
  normalizeHandle,
  parseTokenList,
  permissionModeLabel,
  previewBotImport,
  recordMemoryWrite,
  removeConnectorAcl,
  removeOwnerIdentity,
  requiresExternalExposureWarning,
  restoreMemorySnapshot,
  sanitizeDelegationIds,
  slugifyBotId,
  undoMemory,
  uniqueBotId,
  upsertConnectorAcl,
  validateBackend,
  validateBotId,
  validateConnector,
  validateConnectorsConfig,
  validateKeychainRef,
} from './bots.js'
import { useDialog } from './dialog-focus.js'
import { errorCopy } from './error-copy.js'
import { BORROWED_MODELS, accountModels, accountSupport, pickedAccountId } from './app-accounts.js'
import { useSavedAccountChoice } from './use-app-accounts.js'
import { hasTauri, isMobile } from './platform.js'
import { appTag, harnessLabel } from './harness-names.js'
import { findModel, modelDisplayName, prettyModelName } from './model-display.js'
import { useBack } from './use-back.js'
import './devices.css'

const TABS = [
  { id: 'soul', label: 'General', Icon: FileText },
  { id: 'memory', label: 'Memory', Icon: Brain },
  { id: 'connectors', label: 'Connectors', Icon: Plugs },
  { id: 'acl', label: 'Access', Icon: Lock },
  { id: 'import', label: 'Import', Icon: UploadSimple },
]

const BOT_SCHEDULE_FIELDS = [
  ['look_around_cron', 'Look-around'],
  ['memory_upkeep_cron', 'Memory upkeep'],
]

function cloneBundle(bundle) {
  return JSON.parse(JSON.stringify(bundle))
}

function joinList(list) {
  return Array.isArray(list) ? list.join(', ') : ''
}

export default function BotEditorModal({
  open = true,
  initialBot,
  initialTab = 'soul',
  isNew = false,
  templateName = null,
  startAdvanced = false,
  onBrowseTemplates = null,
  existingIds = [],
  allBots = [],
  harnesses = [],
  availableApps = [],
  modelsFor = null,
  apiFor = null,
  capabilities = null,
  connectionState = null,
  onTestConnection = null,
  onListSecretRefs = null,
  onSetSecret = null,
  onDeleteSecret = null,
  onSave,
  onImportComplete = null,
  onClose,
}) {
  const panelRef = useRef(null)
  const appBtnRef = useRef(null)
  const modelBtnRef = useRef(null)
  const accountBtnRef = useRef(null)
  const permBtnRef = useRef(null)
  const frameworkBtnRef = useRef(null)
  const addConnBtnRef = useRef(null)
  const ownerConnBtnRef = useRef(null)
  const addAclBtnRef = useRef(null)
  const testConnBtnRef = useRef(null)
  const folderInputRef = useRef(null)
  const filesInputRef = useRef(null)

  const [tab, setTab] = useState(initialTab)
  const [draft, setDraft] = useState(() => (initialBot ? cloneBundle(initialBot) : null))
  const [originalMemory, setOriginalMemory] = useState(() => initialBot?.memory_md ?? '')
  const [facePickerOpen, setFacePickerOpen] = useState(false)
  const [optionsOpen, setOptionsOpen] = useState(false)
  const optionsRef = useRef(null)
  useEffect(() => {
    if (optionsOpen) optionsRef.current?.scrollIntoView({ block: 'start' })
  }, [optionsOpen])
  const [customIdentity, setCustomIdentity] = useState(false)
  const [picker, setPicker] = useState(null)
  const [error, setError] = useState(null)
  const [saving, setSaving] = useState(false)
  const [historyOpen, setHistoryOpen] = useState(false)
  const [schedulesOpen, setSchedulesOpen] = useState(false)
  const [expandedSnap, setExpandedSnap] = useState(null)
  const [catalog, setCatalog] = useState(null)

  // Remote AG-UI / Mastra write-only auth header & live test state.
  const [remoteAuthValue, setRemoteAuthValue] = useState('')
  const [remoteAuthStatus, setRemoteAuthStatus] = useState(null)
  const [connTestState, setConnTestState] = useState(null)

  // Write-only Vault secret state (never stores or displays secret values back).
  const [storedRefs, setStoredRefs] = useState([])
  const [openVaultKey, setOpenVaultKey] = useState(null)
  const [vaultInput, setVaultInput] = useState('')
  const [vaultBusy, setVaultBusy] = useState(false)
  const [vaultFeedback, setVaultFeedback] = useState({})

  // ACL quick inputs and live access checker state.
  const [ownerConn, setOwnerConn] = useState('github')
  const [ownerReqId, setOwnerReqId] = useState('')
  const [testReq, setTestReq] = useState({ connector: 'github', requester_id: '', channel_id: '', event: '' })

  // Import tab state.
  const [importPreview, setImportPreview] = useState(null)
  const [importPasteSoul, setImportPasteSoul] = useState('')
  const [importPasteManifest, setImportPasteManifest] = useState('')

  useEffect(() => {
    if (!open || !initialBot) return
    setDraft(cloneBundle(initialBot))
    setOriginalMemory(initialBot.memory_md ?? '')
    setCustomIdentity(false)
    setOptionsOpen(startAdvanced)
    setFacePickerOpen(false)
    setTab(initialTab || 'soul')
    setPicker(null)
    setError(null)
    setSaving(false)
    setHistoryOpen(false)
    setSchedulesOpen(false)
    setExpandedSnap(null)
    setImportPreview(null)
    setRemoteAuthValue('')
    setRemoteAuthStatus(null)
    setConnTestState(null)
    setOpenVaultKey(null)
    setVaultInput('')
    setVaultBusy(false)
    setVaultFeedback({})
  }, [open, initialBot, initialTab, startAdvanced])

  useEffect(() => {
    if (!open || !onListSecretRefs) return
    let cancelled = false
    onListSecretRefs()
      .then((res) => {
        if (!cancelled && Array.isArray(res?.refs)) setStoredRefs(res.refs)
      })
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [open, onListSecretRefs])

  useBack(open, onClose)
  useDialog(panelRef, onClose, { open, esc: !picker })

  const appId = draft?.config.harness_id
  // A bot on another framework runs no App, so it has no App account.
  const accountId = draft?.config.backend ? null : draft?.config.app_account_id ?? null
  const accountChoice = useSavedAccountChoice({
    apiFor, capabilities,
    appId: open && !draft?.config.backend ? appId : null,
    savedId: accountId,
    planHere: hasTauri && !isMobile,
  })
  const accountPlan = accountChoice?.selected.plan === true
  const listsAccounts = accountSupport(capabilities?.harnesses?.find((app) => app.id === appId)).models
  useEffect(() => {
    if (!open || !appId || !modelsFor) return
    let cancelled = false
    const settle = ({ models, borrowed }) => {
      if (!cancelled) setCatalog({ appId, accountId, models, borrowed })
    }
    accountModels({
      accountId,
      support: { models: listsAccounts },
      plan: accountPlan,
      own: () => apiFor(null).appAccountModels(appId, accountId),
      existing: () => modelsFor(appId),
    }).then(settle, () => settle({ models: [], borrowed: false }))
    return () => { cancelled = true }
  }, [open, appId, accountId, accountPlan, listsAccounts, modelsFor, apiFor, connectionState])

  const snapshots = useMemo(() => listMemorySnapshots(draft?.memory_history), [draft?.memory_history])
  const appChoices = useMemo(() => {
    const list = availableApps.length > 0 ? availableApps : harnesses
    const items = list.map((app) => ({
      id: typeof app === 'string' ? app : app.id,
      name: harnessLabel(app, harnesses) || (typeof app === 'string' ? app : app.id),
      tag: appTag(typeof app === 'string' ? app : app.id),
    }))
    if (draft?.config?.harness_id && !items.some((item) => item.id === draft.config.harness_id)) {
      items.unshift({
        id: draft.config.harness_id,
        name: harnessLabel(draft.config.harness_id, harnesses) || draft.config.harness_id,
      })
    }
    if (items.length === 0) items.push({ id: 'claude', name: 'Claude Code' })
    return items
  }, [availableApps, harnesses, draft?.config?.harness_id])

  const testResult = useMemo(() => {
    if (!draft) return null
    return checkBotAccess(draft.acl, {
      connector: testReq.connector,
      requester_id: testReq.requester_id,
      channel_id: testReq.channel_id.trim() || null,
      event: testReq.event.trim() || null,
    })
  }, [draft, testReq])

  const delegatableBots = useMemo(() => {
    const selfId = draft?.config?.id ?? ''
    return (Array.isArray(allBots) ? allBots : []).filter(
      (item) =>
        item?.config?.id &&
        item.config.id !== selfId &&
        item.config.deleted_at == null &&
        item.config.enabled !== false,
    )
  }, [allBots, draft?.config?.id])

  const storedRefSet = useMemo(() => new Set(storedRefs), [storedRefs])

  if (!open || !draft) return null

  const creating = isNew && initialTab !== 'import'
  const fromTemplate = creating && Boolean(templateName)
  const mayBrowseTemplates = creating && !fromTemplate && !initialBot.config.name && onBrowseTemplates &&
    JSON.stringify(draft) === JSON.stringify(initialBot)
  const chosenFace = botFace(draft.config.id, draft.config.avatar)
  const draftAppName = harnessLabel(draft.config.harness_id, harnesses) || draft.config.harness_id
  const listed = catalog?.appId === appId && catalog.accountId === accountId ? catalog : null
  const models = listed?.models ?? []
  const selectedModel = findModel(models, draft.config.model)?.model ?? draft.config.model ?? ''
  const draftModelName = modelDisplayName(models, draft.config.model, appId) ?? 'App default'
  const scheduleValues = BOT_SCHEDULE_FIELDS.map(([field]) => draft.config[field])
  const scheduleStatus = scheduleValues.every((value) => value === AUTO_SCHEDULE) ? 'Both on Auto'
    : scheduleValues.every((value) => value == null) ? 'Both off' : 'Custom settings'
  const dialogTitle = creating ? 'Create a bot' : isNew ? 'Import bot' : `Configure ${draft.config.name}`

  const backend = draft.config.backend ?? null
  const isRemoteBackend = backend?.kind === 'remote_ag_ui' || backend?.kind === 'remote_mastra'
  const remoteEndpoint =
    backend?.kind === 'remote_mastra' ? backend.base_url ?? '' : backend?.endpoint ?? ''
  const remoteFramework =
    backend?.kind === 'remote_mastra' ? 'mastra' : backend?.framework || 'langgraph'
  const remoteAgentId = backend?.kind === 'remote_mastra' ? backend.agent_id ?? '' : ''
  const remoteAuthRef = backend?.auth_header_secret_ref ?? ''
  const delegationIds = sanitizeDelegationIds(draft.config.delegation_bot_ids, draft.config.id)

  const updateConfig = (patch) => {
    setError(null)
    setDraft({ ...draft, config: { ...draft.config, ...patch } })
  }

  const switchBackendMode = (mode) => {
    setConnTestState(null)
    setRemoteAuthStatus(null)
    if (mode === 'local') {
      updateConfig({ backend: null })
      return
    }
    const existing = isRemoteBackend ? backend : null
    updateConfig({
      backend: existing ?? {
        kind: 'remote_ag_ui',
        endpoint: '',
        framework: 'langgraph',
      },
    })
  }

  const updateRemoteBackend = ({ endpoint, framework, agent_id, auth_header_secret_ref }) => {
    setConnTestState(null)
    const nextEndpoint = endpoint !== undefined ? endpoint : remoteEndpoint
    const nextFramework = framework !== undefined ? framework : remoteFramework
    const nextAgentId = agent_id !== undefined ? agent_id : remoteAgentId
    const nextAuthRef = auth_header_secret_ref !== undefined ? auth_header_secret_ref : remoteAuthRef
    const cleanAuthRef = String(nextAuthRef ?? '').trim()
    if (nextFramework === 'mastra' && String(nextAgentId ?? '').trim()) {
      updateConfig({
        backend: {
          kind: 'remote_mastra',
          base_url: nextEndpoint,
          agent_id: nextAgentId,
          ...(cleanAuthRef ? { auth_header_secret_ref: cleanAuthRef } : {}),
        },
      })
      return
    }
    updateConfig({
      backend: {
        kind: 'remote_ag_ui',
        endpoint: nextEndpoint,
        framework: nextFramework,
        ...(cleanAuthRef ? { auth_header_secret_ref: cleanAuthRef } : {}),
      },
    })
  }

  const handleSaveRemoteAuthToVault = async () => {
    if (!onSetSecret || !remoteAuthValue) return
    const targetRef =
      remoteAuthRef.trim() || `openremote/bots/${slugifyBotId(draft.config.id || 'remote-bot')}/agui-auth`
    const refErr = validateKeychainRef('backend.auth_header_secret_ref', targetRef)
    if (refErr) {
      setRemoteAuthStatus({ ok: false, text: refErr })
      return
    }
    setVaultBusy(true)
    setRemoteAuthStatus(null)
    try {
      await onSetSecret(targetRef, remoteAuthValue)
      setRemoteAuthValue('')
      setStoredRefs((prev) => (prev.includes(targetRef) ? prev : [...prev, targetRef]))
      updateRemoteBackend({ auth_header_secret_ref: targetRef })
      setRemoteAuthStatus({ ok: true, text: 'Saved to encrypted Vault (value hidden).' })
    } catch (err) {
      setRemoteAuthStatus({ ok: false, text: errorCopy(err) })
    } finally {
      setVaultBusy(false)
    }
  }

  const handleTestRemoteConnection = async () => {
    if (!onTestConnection) return
    setConnTestState({ pending: true, text: 'Testing connection...' })
    try {
      const payload =
        backend?.kind === 'remote_mastra'
          ? {
              endpoint: remoteEndpoint,
              base_url: remoteEndpoint,
              agent_id: remoteAgentId,
              framework: 'mastra',
              auth_header: remoteAuthValue || undefined,
              auth_header_secret_ref: remoteAuthRef.trim() || undefined,
            }
          : {
              endpoint: remoteEndpoint,
              framework: remoteFramework,
              auth_header: remoteAuthValue || undefined,
              auth_header_secret_ref: remoteAuthRef.trim() || undefined,
            }
      const res = await onTestConnection(payload)
      if (res?.ok) {
        const latency = typeof res.latency_ms === 'number' ? ` (${res.latency_ms} ms)` : ''
        setConnTestState({
          ok: true,
          text: res.message ? `${res.message}${latency}` : `Connected${latency}.`,
        })
      } else {
        setConnTestState({
          ok: false,
          text: res?.error || res?.message || 'Connection test failed.',
        })
      }
    } catch (err) {
      setConnTestState({ ok: false, text: errorCopy(err) })
    }
  }

  const toggleDelegationTarget = (targetId) => {
    if (targetId === draft.config.id) return
    const next = delegationIds.includes(targetId)
      ? delegationIds.filter((x) => x !== targetId)
      : [...delegationIds, targetId]
    updateConfig({ delegation_bot_ids: sanitizeDelegationIds(next, draft.config.id) })
  }

  const handleSaveConnectorSecret = async (fieldKey, currentRef, defaultRef, onApplyRef) => {
    if (!onSetSecret || !vaultInput) return
    const targetRef = currentRef.trim() || defaultRef
    const refErr = validateKeychainRef('key_ref', targetRef)
    if (refErr) {
      setVaultFeedback((prev) => ({ ...prev, [fieldKey]: { ok: false, text: refErr } }))
      return
    }
    setVaultBusy(true)
    setVaultFeedback((prev) => ({ ...prev, [fieldKey]: null }))
    try {
      await onSetSecret(targetRef, vaultInput)
      setVaultInput('')
      setOpenVaultKey(null)
      setStoredRefs((prev) => (prev.includes(targetRef) ? prev : [...prev, targetRef]))
      if (targetRef !== currentRef.trim()) onApplyRef(targetRef)
      setVaultFeedback((prev) => ({
        ...prev,
        [fieldKey]: { ok: true, text: 'Saved to encrypted Vault (value hidden).' },
      }))
    } catch (err) {
      setVaultFeedback((prev) => ({ ...prev, [fieldKey]: { ok: false, text: errorCopy(err) } }))
    } finally {
      setVaultBusy(false)
    }
  }

  const handleDeleteConnectorSecret = async (fieldKey, refId) => {
    if (!onDeleteSecret || !refId.trim()) return
    setVaultBusy(true)
    try {
      await onDeleteSecret(refId.trim())
      setStoredRefs((prev) => prev.filter((item) => item !== refId.trim()))
      setVaultFeedback((prev) => ({
        ...prev,
        [fieldKey]: { ok: true, text: 'Removed secret from Vault.' },
      }))
    } catch (err) {
      setVaultFeedback((prev) => ({ ...prev, [fieldKey]: { ok: false, text: errorCopy(err) } }))
    } finally {
      setVaultBusy(false)
    }
  }

  const handleNameChange = (nextName) => {
    setError(null)
    if (isNew && !customIdentity) {
      const slug = slugifyBotId(nextName || 'new-bot')
      const nextId = uniqueBotId(slug, existingIds)
      updateConfig({
        name: nextName,
        id: nextId,
        handle: slug,
      })
      return
    }
    updateConfig({ name: nextName })
  }

  const updateConnectors = (nextList) => {
    setError(null)
    setDraft({ ...draft, connectors: { version: SCHEMA_VERSION, connectors: nextList } })
  }

  const updateAcl = (nextAcl) => {
    setError(null)
    setDraft({ ...draft, acl: nextAcl })
  }

  const anchorFor = (ref) => {
    const rect = ref.current?.getBoundingClientRect()
    return rect ? { left: rect.left, top: rect.bottom + 4 } : null
  }

  const handleSave = async () => {
    if (saving) return
    const id = String(draft.config.id ?? '').trim()
    const idErr = validateBotId(id)
    if (idErr) {
      setTab('soul')
      setError(idErr)
      return
    }
    if (isNew && existingIds.includes(id)) {
      setTab('soul')
      setError(`A bot with id '${id}' already exists. Pick a different id.`)
      return
    }
    const name = String(draft.config.name ?? '').trim()
    if (!name) {
      setTab('soul')
      setError('Give this bot a display name.')
      return
    }
    const handleRes = normalizeHandle(draft.config.handle)
    if (!handleRes.ok) {
      setTab('soul')
      setError(handleRes.error)
      return
    }

    if (accountChoice?.lost) {
      setTab('soul')
      setOptionsOpen(true)
      setError('Choose an App account for this bot.')
      return
    }

    const invalidSchedule = BOT_SCHEDULE_FIELDS.find(([field]) => {
      const value = draft.config[field]
      return value != null && value !== AUTO_SCHEDULE && value !== initialBot?.config[field] && !hasCronInput(value)
    })
    if (invalidSchedule) {
      setTab('soul')
      setSchedulesOpen(true)
      setError(`${invalidSchedule[1]}: enter a five-field cron expression or choose Auto or Off.`)
      return
    }

    let nextBackend = isRemoteBackend ? normalizeBackend(draft.config.backend) : null
    if (isRemoteBackend && remoteAuthValue) {
      if (!onSetSecret) {
        setTab('soul')
        setError('Connect to the local daemon before saving a remote Authorization header into Vault.')
        return
      }
      const targetRef =
        remoteAuthRef.trim() || `openremote/bots/${slugifyBotId(id)}/agui-auth`
      const refErr = validateKeychainRef('backend.auth_header_secret_ref', targetRef)
      if (refErr) {
        setTab('soul')
        setError(refErr)
        return
      }
      setSaving(true)
      setError(null)
      try {
        await onSetSecret(targetRef, remoteAuthValue)
        setRemoteAuthValue('')
        setStoredRefs((prev) => (prev.includes(targetRef) ? prev : [...prev, targetRef]))
        nextBackend = normalizeBackend({ ...nextBackend, auth_header_secret_ref: targetRef })
        setDraft((prev) => (prev ? { ...prev, config: { ...prev.config, backend: nextBackend } } : prev))
      } catch (err) {
        setError(errorCopy(err))
        setSaving(false)
        return
      }
    }

    const backendErr = validateBackend(nextBackend)
    if (backendErr) {
      setTab('soul')
      setError(backendErr)
      setSaving(false)
      return
    }

    const cleanedConnectors = (draft.connectors?.connectors ?? []).map(cleanConnector).filter(Boolean)
    const connErr = validateConnectorsConfig({ version: SCHEMA_VERSION, connectors: cleanedConnectors })
    if (connErr) {
      setTab('connectors')
      setError(connErr)
      setSaving(false)
      return
    }

    let prepared = {
      ...draft,
      config: {
        ...draft.config,
        id,
        name,
        handle: handleRes.value,
        avatar: draft.config.avatar?.trim() || name.slice(0, 2).toUpperCase(),
        backend: nextBackend,
        isolated_computer: Boolean(draft.config.isolated_computer),
        delegation_bot_ids: sanitizeDelegationIds(draft.config.delegation_bot_ids, id),
        owner_name: draft.config.owner_name?.trim() || null,
        look_around_cron: draft.config.look_around_cron?.trim() || null,
        memory_upkeep_cron: draft.config.memory_upkeep_cron?.trim() || null,
      },
      connectors: { version: SCHEMA_VERSION, connectors: cleanedConnectors },
    }
    if (!isNew && prepared.memory_md !== originalMemory) {
      prepared = recordMemoryWrite({ ...prepared, memory_md: originalMemory }, prepared.memory_md)
    }

    setSaving(true)
    setError(null)
    try {
      await onSave(prepared)
      onClose()
    } catch (err) {
      setError(errorCopy(err))
      setSaving(false)
    }
  }

  const handleUndoInModal = () => {
    const res = undoMemory(draft)
    if (!res) return
    setDraft(res.bundle)
    setOriginalMemory(res.bundle.memory_md)
  }

  const handleRestoreInModal = (snapshotId) => {
    const res = restoreMemorySnapshot(draft, snapshotId)
    if (!res) return
    setDraft(res.bundle)
    setOriginalMemory(res.bundle.memory_md)
  }

  const handleFilesSelected = async (fileList) => {
    const picked = [...(fileList ?? [])]
    if (!picked.length) return
    const loaded = []
    for (const file of picked) {
      const relativePath = file.webkitRelativePath || file.name
      let content = ''
      if (file.size <= 2 * 1024 * 1024) {
        try {
          content = await file.text()
        } catch {
          content = ''
        }
      }
      loaded.push({ relativePath, content, size: file.size })
    }
    setImportPreview(
      previewBotImport(loaded, {
        harnessId: draft.config.harness_id,
        ownerName: draft.config.owner_name,
        existingIds,
      }),
    )
  }

  const handlePreviewPaste = () => {
    const files = []
    if (importPasteSoul.trim()) files.push({ relativePath: 'SOUL.md', content: importPasteSoul })
    if (importPasteManifest.trim()) files.push({ relativePath: 'bot.json', content: importPasteManifest })
    setImportPreview(
      previewBotImport(files, {
        folderName: draft.config.name || 'imported-bot',
        harnessId: draft.config.harness_id,
        ownerName: draft.config.owner_name,
        existingIds,
      }),
    )
  }

  const applyImportAsNew = async () => {
    if (!importPreview?.ok || !importPreview.bundle) return
    if (onImportComplete) {
      setSaving(true)
      setError(null)
      try {
        await onImportComplete(importPreview.bundle)
        onClose()
      } catch (err) {
        setError(errorCopy(err))
        setSaving(false)
      }
      return
    }
    setDraft(cloneBundle(importPreview.bundle))
    setTab('soul')
  }

  const connectorList = draft.connectors?.connectors ?? []
  const aclRules = draft.acl?.rules ?? []
  const existingAclKinds = new Set(aclRules.map((rule) => rule.connector))
  const addableAclSpecs = CONNECTOR_SPECS.filter((spec) => !existingAclKinds.has(spec.kind))

  return (
    <div
      className="dv-modal-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose()
      }}
    >
      <div
        ref={panelRef}
        className="dv-modal bt-modal"
        role="dialog"
        aria-modal="true"
        aria-label={dialogTitle}
        data-bot-entry={creating ? 'create' : undefined}
        tabIndex={-1}
        onKeyDown={(e) => {
          if (e.key !== 'Enter' || (!e.ctrlKey && !e.metaKey) || e.nativeEvent.isComposing ||
            picker || tab === 'import' || e.repeat || e.defaultPrevented) return
          e.preventDefault()
          void handleSave()
        }}
      >
        <div className="dv-modal-head">
          <h2 className="dv-modal-title">{dialogTitle}</h2>
          <button type="button" className="dv-modal-close" onClick={onClose} title="Close">
            <X size={14} weight="bold" />
          </button>
        </div>

        {!isNew && <div className="bt-modal-tabs" role="group" aria-label="Bot settings sections">
          {TABS.map(({ id, label, Icon }) => (
            <button
              key={id}
              type="button"
              aria-pressed={tab === id}
              className={`bt-tab${tab === id ? ' is-active' : ''}`}
              onClick={() => {
                setPicker(null)
                setTab(id)
              }}
            >
              <Icon size={13} aria-hidden="true" />
              {label}
            </button>
          ))}
        </div>}

        {error && (
          <p className="bt-modal-error" role="alert">
            {error}
          </p>
        )}

        <div className="bt-modal-body">
          {tab === 'soul' && (
            <div className="bt-form-stack">
              <div className="bt-editor-identity">
                <button type="button" className="bt-identity-picker" aria-label="Change bot face"
                  title="Change bot face" aria-expanded={facePickerOpen} onClick={() => setFacePickerOpen(!facePickerOpen)}>
                  <BotFace botId={draft.config.id} avatar={draft.config.avatar} className="bt-face--editor" />
                  <PencilSimple size={13} aria-hidden="true" />
                </button>
                <label className="bt-field">
                  <span>Bot name</span>
                  <input type="text" value={draft.config.name}
                    onChange={(e) => handleNameChange(e.target.value)}
                    placeholder="e.g. Writing helper" data-dialog-initial={creating ? true : undefined} />
                </label>
              </div>
              {facePickerOpen && (
                <div className="bt-face-picker" role="group" aria-label="Bot face">
                  {BOT_FACES.map((face) => (
                    <button key={face.id} type="button" className="bt-face-choice"
                      aria-label={face.name} title={face.name} aria-pressed={chosenFace.id === face.id}
                      onClick={() => updateConfig({ avatar: faceAvatar(face.id) })}>
                      <BotFace avatar={faceAvatar(face.id)} />
                    </button>
                  ))}
                </div>
              )}
              <label className="bt-field bt-brief">
                <span>{creating ? 'What should it do?' : 'Instructions (SOUL.md)'}</span>
                <textarea className="bt-md-editor" rows={creating ? 4 : 8} value={draft.soul_md}
                  onChange={(e) => setDraft({ ...draft, soul_md: e.target.value })}
                  placeholder="Help me write short, friendly replies to messages I paste here."
                  spellCheck={creating} />
                {fromTemplate && <small className="bt-field-note">You can edit these instructions from {templateName}.</small>}
              </label>

              {creating && (
                <button type="button" className="bt-options-toggle" ref={optionsRef}
                  aria-expanded={optionsOpen} onClick={() => setOptionsOpen(!optionsOpen)}>
                  <span>More options</span>
                  <small>{isRemoteBackend ? 'Remote bot' : draftAppName} · {permissionModeLabel(draft.config.permission_mode)}</small>
                  <CaretDown size={14} aria-hidden="true" />
                </button>
              )}
              <div className="bt-form-stack" hidden={creating && !optionsOpen}>
              <div className="bt-field">
                <span>How this bot runs</span>
                <div className="bt-seg" role="radiogroup" aria-label="Backend engine">
                  <button
                    type="button"
                    role="radio"
                    aria-checked={!isRemoteBackend}
                    className={`bt-seg-btn${!isRemoteBackend ? ' is-selected' : ''}`}
                    onClick={() => switchBackendMode('local')}
                  >
                    Installed App
                  </button>
                  <button
                    type="button"
                    role="radio"
                    aria-checked={isRemoteBackend}
                    className={`bt-seg-btn${isRemoteBackend ? ' is-selected' : ''}`}
                    onClick={() => switchBackendMode('remote')}
                  >
                    Remote AG-UI / Mastra
                  </button>
                </div>
              </div>

              {!isRemoteBackend ? (
                <div className="bt-form-grid">
                  <div className="bt-field">
                    <span>App</span>
                    <button
                      ref={appBtnRef}
                      type="button"
                      className="dv-select"
                      data-picker="bot-app"
                      aria-label={`Choose App, ${draftAppName}`}
                      aria-haspopup="listbox"
                      aria-expanded={picker === 'app'}
                      onClick={() => setPicker(picker === 'app' ? null : 'app')}
                    >
                      <span className="bt-select-val">
                        <HarnessMark harness={draft.config.harness_id} size={14} />
                        <span>{draftAppName}</span>
                      </span>
                      <CaretDown size={12} aria-hidden="true" />
                    </button>
                  </div>

                  <div className="bt-field">
                    <span>Model</span>
                    <button
                      ref={modelBtnRef}
                      type="button"
                      className="dv-select"
                      data-picker="bot-model"
                      aria-label={`Choose model, ${draftModelName}`}
                      aria-haspopup="listbox"
                      aria-expanded={picker === 'model'}
                      onClick={() => setPicker(picker === 'model' ? null : 'model')}
                    >
                      <span className="bt-select-val"><span>{draftModelName}</span></span>
                      <CaretDown size={12} aria-hidden="true" />
                    </button>
                  </div>

                  <div className="bt-field">
                    <span>Approval policy</span>
                    <button
                      ref={permBtnRef}
                      type="button"
                      className="dv-select"
                      data-picker="bot-perm"
                      aria-label={`Choose approval policy, ${permissionModeLabel(draft.config.permission_mode)}`}
                      aria-haspopup="listbox"
                      aria-expanded={picker === 'perm'}
                      onClick={() => setPicker(picker === 'perm' ? null : 'perm')}
                    >
                      <span>{permissionModeLabel(draft.config.permission_mode)}</span>
                      <CaretDown size={12} aria-hidden="true" />
                    </button>
                  </div>

                  {/* The free place beside the approval policy, so its arrival moves nothing. */}
                  {accountChoice && <div className="bt-field">
                    <span>App account</span>
                    <button
                      ref={accountBtnRef}
                      type="button"
                      className="dv-select"
                      data-picker="bot-account"
                      aria-label={`Choose App account, ${accountChoice.selected.name}`}
                      aria-haspopup="listbox"
                      aria-expanded={picker === 'account'}
                      onClick={() => setPicker(picker === 'account' ? null : 'account')}
                    >
                      <span className={accountChoice.selected.veiled ? 'pv' : undefined}>{accountChoice.selected.name}</span>
                      <CaretDown size={12} aria-hidden="true" />
                    </button>
                    {(accountChoice.problem || accountId || initialBot?.config.app_account_id) && (
                      <p className="bt-section-hint bt-account-note" role="status">{accountChoice.problem}</p>
                    )}
                  </div>}
                </div>
              ) : (
                <div className="bt-remote-panel">
                  <div className="bt-form-grid">
                    <div className="bt-field">
                      <span>Framework</span>
                      <button
                        ref={frameworkBtnRef}
                        type="button"
                        className="dv-select"
                        data-picker="bot-framework"
                        aria-label={`Choose framework, ${aguiFrameworkLabel(remoteFramework)}`}
                        aria-haspopup="listbox"
                        aria-expanded={picker === 'framework'}
                        onClick={() => setPicker(picker === 'framework' ? null : 'framework')}
                      >
                        <span className="bt-select-val">
                          <Globe size={14} aria-hidden="true" />
                          <span>{aguiFrameworkLabel(remoteFramework)}</span>
                        </span>
                        <CaretDown size={12} aria-hidden="true" />
                      </button>
                    </div>

                    <div className="bt-field">
                      <span>Approval policy</span>
                      <button
                        ref={permBtnRef}
                        type="button"
                        className="dv-select"
                        data-picker="bot-perm"
                        aria-label={`Choose approval policy, ${permissionModeLabel(draft.config.permission_mode)}`}
                        aria-haspopup="listbox"
                        aria-expanded={picker === 'perm'}
                        onClick={() => setPicker(picker === 'perm' ? null : 'perm')}
                      >
                        <span>{permissionModeLabel(draft.config.permission_mode)}</span>
                        <CaretDown size={12} aria-hidden="true" />
                      </button>
                    </div>
                  </div>

                  <label className="bt-field">
                    <span>{remoteFramework === 'mastra' ? 'Mastra base or AG-UI endpoint URL' : 'Endpoint URL'}</span>
                    <input
                      type="url"
                      className="bt-mono-input"
                      value={remoteEndpoint}
                      onChange={(e) => updateRemoteBackend({ endpoint: e.target.value })}
                      placeholder="https://agent.example.com/agui"
                      spellCheck={false}
                    />
                  </label>

                  {remoteFramework === 'mastra' && (
                    <label className="bt-field">
                      <span>Mastra agent id (optional for AG-UI, required for Mastra API)</span>
                      <input
                        type="text"
                        className="bt-mono-input"
                        value={remoteAgentId}
                        onChange={(e) => updateRemoteBackend({ agent_id: e.target.value })}
                        placeholder="research-agent"
                        spellCheck={false}
                      />
                    </label>
                  )}

                  <div className="bt-form-grid">
                    <label className="bt-field">
                      <span className="bt-field-title-row">
                        <span>Auth header Vault ref (optional)</span>
                        {remoteAuthRef.trim() && storedRefSet.has(remoteAuthRef.trim()) && (
                          <span className="bt-vault-badge">
                            <Check size={10} weight="bold" aria-hidden="true" />
                            In Vault
                          </span>
                        )}
                      </span>
                      <input
                        type="text"
                        className="bt-mono-input"
                        value={remoteAuthRef}
                        onChange={(e) => updateRemoteBackend({ auth_header_secret_ref: e.target.value })}
                        placeholder={`openremote/bots/${draft.config.id || 'remote'}/agui-auth`}
                        spellCheck={false}
                      />
                    </label>

                    <label className="bt-field">
                      <span>Authorization header (write-only)</span>
                      <div className="bt-vault-inline">
                        <input
                          type="password"
                          className="bt-mono-input"
                          value={remoteAuthValue}
                          onChange={(e) => {
                            setRemoteAuthValue(e.target.value)
                            setRemoteAuthStatus(null)
                          }}
                          placeholder="Bearer ..."
                          autoComplete="off"
                          spellCheck={false}
                        />
                        {onSetSecret && (
                          <button
                            type="button"
                            className="bt-btn bt-btn--sm"
                            disabled={!remoteAuthValue || vaultBusy}
                            onClick={handleSaveRemoteAuthToVault}
                            title="Store Authorization header in encrypted daemon Vault"
                          >
                            <Key size={12} aria-hidden="true" />
                            Save
                          </button>
                        )}
                      </div>
                    </label>
                  </div>

                  {remoteAuthStatus && (
                    <p
                      className={`bt-status-line ${remoteAuthStatus.ok ? 'bt-status-ok' : 'bt-status-err'}`}
                      role="status"
                    >
                      {remoteAuthStatus.text}
                    </p>
                  )}

                  <div className="bt-remote-actions">
                    <button
                      type="button"
                      className="bt-btn bt-btn--sm"
                      disabled={!remoteEndpoint.trim() || connTestState?.pending || !onTestConnection}
                      onClick={handleTestRemoteConnection}
                    >
                      <Globe size={13} aria-hidden="true" />
                      {connTestState?.pending ? 'Testing...' : 'Test connection'}
                    </button>
                    {connTestState && !connTestState.pending && (
                      <span
                        className={`bt-status-line ${connTestState.ok ? 'bt-status-ok' : 'bt-status-err'}`}
                        role="status"
                      >
                        {connTestState.text}
                      </span>
                    )}
                  </div>
                </div>
              )}

              {requiresExternalExposureWarning(draft.config.permission_mode) && (
                <div className="bt-alert" role="alert">
                  <Warning size={14} aria-hidden="true" />
                  <span>
                    Full access exposes broad tool rights. Keep external connectors restricted under
                    Access.
                  </span>
                </div>
              )}

              <section className="bt-subcard bt-delegation-card" aria-label="Delegation and isolation">
                {delegatableBots.length > 0 && (
                  <div className="bt-field">
                    <span>Who this Bot can ask for help</span>
                    <div className="bt-group-checks" role="group" aria-label="Delegation targets">
                      {delegatableBots.map((candidate) => {
                        const targetId = candidate.config.id
                        const selected = delegationIds.includes(targetId)
                        return (
                          <button
                            key={targetId}
                            type="button"
                            className={`bt-cat-pill${selected ? ' is-on' : ''}`}
                            aria-pressed={selected}
                            onClick={() => toggleDelegationTarget(targetId)}
                          >
                            @{candidate.config.handle}
                          </button>
                        )
                      })}
                    </div>
                  </div>
                )}

                <label className="bt-inline-toggle bt-isolated-toggle">
                  <Toggle
                    checked={Boolean(draft.config.isolated_computer)}
                    onChange={() =>
                      updateConfig({ isolated_computer: !draft.config.isolated_computer })
                    }
                    label="Isolated computer"
                  />
                  <span>
                    <strong>Isolated computer</strong> - run commands and files inside this bot&apos;s
                    isolated workspace.
                  </span>
                </label>
              </section>

              <details className="bt-advanced bt-schedules" open={schedulesOpen}
                onToggle={(event) => setSchedulesOpen(event.currentTarget.open)}>
                <summary>
                  <CaretDown size={14} aria-hidden="true" />
                  <span>Schedules</span>
                  <span className="bt-schedule-status">{scheduleStatus}</span>
                </summary>
                <div className="bt-schedules-panel">
                  <p className="bt-field-note">On Auto, the bot decides when to run.</p>
                  {BOT_SCHEDULE_FIELDS.map(([field, label]) => (
                    <BotSchedule key={field} label={label} value={draft.config[field]}
                      onChange={(value) => updateConfig({ [field]: value })} />
                  ))}
                  <p className="bt-field-note">Preferences are saved. Background runs aren’t active in this build.</p>
                </div>
              </details>

              <details className="bt-advanced">
                <summary><CaretDown size={14} aria-hidden="true" /> Handle, folder and initials</summary>
                <div className="bt-form-stack">
                  <div className="bt-form-grid">
                    <label className="bt-field">
                      <span>Handle (@mention)</span>
                      <input
                        type="text"
                        className="bt-mono-input"
                        value={draft.config.handle}
                        onChange={(e) => {
                          setCustomIdentity(true)
                          updateConfig({ handle: e.target.value })
                        }}
                        placeholder="pr-reviewer"
                      />
                    </label>
                    <label className="bt-field">
                      <span>Folder id</span>
                      <input
                        type="text"
                        className="bt-mono-input"
                        value={draft.config.id}
                        disabled={!isNew}
                        onChange={(e) => {
                          setCustomIdentity(true)
                          updateConfig({ id: e.target.value.toLowerCase() })
                        }}
                        placeholder="pr-reviewer"
                      />
                    </label>
                    <label className="bt-field">
                      <span>Avatar initials (optional)</span>
                      <input
                        type="text"
                        maxLength={4}
                        className="bt-mono-input"
                        value={isFaceAvatar(draft.config.avatar) ? '' : draft.config.avatar ?? ''}
                        onChange={(e) => {
                          updateConfig({ avatar: e.target.value })
                        }}
                        placeholder="PR"
                      />
                    </label>
                  </div>
                </div>
              </details>
              </div>
            </div>
          )}

          {tab === 'memory' && (
            <div className="bt-form-stack">
              <div className="bt-seg" role="radiogroup" aria-label="Memory mode">
                {MEMORY_MODES.map((entry) => {
                  const selected = draft.config.memory_mode === entry.id
                  return (
                    <button
                      key={entry.id}
                      type="button"
                      role="radio"
                      aria-checked={selected}
                      className={`bt-seg-btn${selected ? ' is-selected' : ''}`}
                      onClick={() => updateConfig({ memory_mode: entry.id })}
                    >
                      {entry.label}
                    </button>
                  )
                })}
              </div>

              {draft.config.memory_mode === 'harness_native' && (
                <p className="bt-section-hint">
                  MEMORY.md is not injected while App native memory is selected; notes stay saved on
                  disk.
                </p>
              )}

              <div className="bt-mem-toolbar">
                <span className="bt-field-label">MEMORY.md</span>
                <div className="bt-mem-actions">
                  <button
                    type="button"
                    className="bt-btn bt-btn--sm"
                    disabled={snapshots.length === 0}
                    onClick={handleUndoInModal}
                    title={
                      snapshots.length > 0
                        ? `Restore ${snapshots[0].id}`
                        : 'No previous snapshot yet'
                    }
                  >
                    <ArrowCounterClockwise size={12} aria-hidden="true" />
                    Undo
                  </button>
                  <button
                    type="button"
                    className={`bt-btn bt-btn--sm${historyOpen ? ' is-on' : ''}`}
                    aria-expanded={historyOpen}
                    onClick={() => setHistoryOpen((openNow) => !openNow)}
                  >
                    History ({snapshots.length})
                  </button>
                </div>
              </div>

              <textarea
                className="bt-md-editor"
                rows={9}
                value={draft.memory_md}
                aria-label="MEMORY.md editor"
                onChange={(e) => setDraft({ ...draft, memory_md: e.target.value })}
                placeholder="# Memory&#10;&#10;- Durable conventions and high-risk areas..."
                spellCheck={false}
              />

              {historyOpen && (
                <section className="bt-history-drawer" aria-label="Memory snapshot history">
                  {snapshots.length === 0 ? (
                    <p className="bt-quiet-line">
                      No snapshots yet. Saved edits to MEMORY.md create restore points automatically.
                    </p>
                  ) : (
                    <ul className="bt-history-list">
                      {snapshots.map((snap) => {
                        const openSnap = expandedSnap === snap.id
                        return (
                          <li key={snap.id} className="bt-history-item">
                            <div className="bt-history-row">
                              <button
                                type="button"
                                className="bt-history-id"
                                aria-expanded={openSnap}
                                onClick={() => setExpandedSnap(openSnap ? null : snap.id)}
                              >
                                {snap.id}
                              </button>
                              <span className="bt-time">{formatBytes(snap.size_bytes)}</span>
                              <button
                                type="button"
                                className="bt-btn bt-btn--sm"
                                onClick={() => handleRestoreInModal(snap.id)}
                              >
                                Restore
                              </button>
                            </div>
                            {openSnap && (
                              <pre className="bt-file-preview pv">
                                {snap.content || '(Empty snapshot)'}
                              </pre>
                            )}
                          </li>
                        )
                      })}
                    </ul>
                  )}
                </section>
              )}
            </div>
          )}

          {tab === 'connectors' && (
            <div className="bt-form-stack">
              <div className="bt-section-bar">
                <p className="bt-section-hint">
                  Use OS keychain reference ids only (raw API keys and tokens are rejected).
                </p>
                <button
                  ref={addConnBtnRef}
                  type="button"
                  className="bt-btn bt-btn--sm"
                  data-picker="bot-add-connector"
                  aria-haspopup="listbox"
                  aria-expanded={picker === 'add-conn'}
                  onClick={() => setPicker(picker === 'add-conn' ? null : 'add-conn')}
                >
                  <Plus size={13} weight="bold" aria-hidden="true" />
                  Add connector
                  <CaretDown size={11} aria-hidden="true" />
                </button>
              </div>

              {connectorList.length === 0 ? (
                <p className="bt-quiet-line">
                  No connectors added. This bot stays local inside RMA.
                </p>
              ) : (
                connectorList.map((conn, index) => {
                  const spec = connectorSpec(conn.kind)
                  if (!spec) return null
                  const patchConn = (patch) => {
                    const next = connectorList.slice()
                    next[index] = { ...conn, ...patch }
                    updateConnectors(next)
                  }
                  const removeConn = () => {
                    updateConnectors(connectorList.filter((_, i) => i !== index))
                  }
                  const cardErr = validateConnector(cleanConnector(conn))

                  return (
                    <section key={`${conn.kind}-${index}`} className="bt-subcard">
                      <header className="bt-subcard-head">
                        <strong>{spec.label}</strong>
                        <div className="bt-subcard-actions">
                          <Toggle
                            checked={conn.enabled !== false}
                            onChange={() => patchConn({ enabled: conn.enabled === false })}
                            label={`Enable ${spec.label} connector`}
                          />
                          <button
                            type="button"
                            className="bt-icon-btn bt-icon-btn--danger"
                            onClick={removeConn}
                            aria-label={`Remove ${spec.label} connector`}
                            title="Remove connector"
                          >
                            <TrashSimple size={14} />
                          </button>
                        </div>
                      </header>

                      <div className="bt-form-grid">
                        {conn.kind === 'webhook' && (
                          <label className="bt-field">
                            <span>Webhook id</span>
                            <input
                              type="text"
                              className="bt-mono-input"
                              value={conn.id ?? ''}
                              onChange={(e) => patchConn({ id: e.target.value.toLowerCase() })}
                              placeholder="ci-alerts"
                            />
                          </label>
                        )}
                        {spec.refFields.map((ref) => {
                          const raw = conn[ref.key] ?? ''
                          const fieldErr =
                            raw.trim().length > 0 || ref.required
                              ? validateKeychainRef(`${spec.kind}.${ref.key}`, raw)
                              : null
                          const fieldKey = `${conn.kind}-${index}-${ref.key}`
                          const defaultRef = `openremote/bots/${slugifyBotId(draft.config.id || 'bot')}/${spec.kind}-${ref.key.replace(/_ref$/, '')}`
                          const inVault = raw.trim().length > 0 && storedRefSet.has(raw.trim())
                          const vaultOpen = openVaultKey === fieldKey
                          const feedback = vaultFeedback[fieldKey]
                          return (
                            <div key={ref.key} className="bt-field">
                              <span className="bt-field-title-row">
                                <span>{ref.label}</span>
                                {inVault && (
                                  <span className="bt-vault-badge">
                                    <Check size={10} weight="bold" aria-hidden="true" />
                                    In Vault
                                  </span>
                                )}
                              </span>
                              <div className="bt-vault-inline">
                                <input
                                  type="text"
                                  className={`bt-mono-input${raw.trim() && fieldErr ? ' is-invalid' : ''}`}
                                  value={raw}
                                  aria-label={ref.label}
                                  onChange={(e) => patchConn({ [ref.key]: e.target.value })}
                                  placeholder={ref.placeholder}
                                  spellCheck={false}
                                />
                                {onSetSecret && (
                                  <button
                                    type="button"
                                    className={`bt-btn bt-btn--sm${vaultOpen ? ' is-on' : ''}`}
                                    aria-expanded={vaultOpen}
                                    onClick={() => {
                                      setVaultInput('')
                                      setOpenVaultKey(vaultOpen ? null : fieldKey)
                                    }}
                                    title="Store secret value in encrypted Vault (write-only)"
                                  >
                                    <Key size={12} aria-hidden="true" />
                                    Vault
                                  </button>
                                )}
                              </div>
                              {vaultOpen && (
                                <div className="bt-vault-row">
                                  <input
                                    type="password"
                                    className="bt-mono-input"
                                    value={vaultInput}
                                    aria-label={`Write-only secret value for ${ref.label}`}
                                    onChange={(e) => setVaultInput(e.target.value)}
                                    placeholder="Paste secret (write-only, never stored in JSON)..."
                                    autoComplete="off"
                                    spellCheck={false}
                                  />
                                  <button
                                    type="button"
                                    className="bt-btn bt-btn--primary bt-btn--sm"
                                    disabled={!vaultInput || vaultBusy}
                                    onClick={() =>
                                      handleSaveConnectorSecret(fieldKey, raw, defaultRef, (nextRef) =>
                                        patchConn({ [ref.key]: nextRef }),
                                      )
                                    }
                                  >
                                    Store in Vault
                                  </button>
                                  {inVault && onDeleteSecret && (
                                    <button
                                      type="button"
                                      className="bt-btn bt-btn--danger bt-btn--sm"
                                      disabled={vaultBusy}
                                      onClick={() => handleDeleteConnectorSecret(fieldKey, raw)}
                                    >
                                      Clear
                                    </button>
                                  )}
                                </div>
                              )}
                              {feedback && (
                                <span
                                  className={`bt-status-line ${feedback.ok ? 'bt-status-ok' : 'bt-status-err'}`}
                                  role="status"
                                >
                                  {feedback.text}
                                </span>
                              )}
                              {raw.trim() && fieldErr && (
                                <span className="bt-field-err">{fieldErr}</span>
                              )}
                            </div>
                          )
                        })}
                        {conn.kind === 'telegram' && (
                          <label className="bt-field">
                            <span>Allowed chat ids</span>
                            <input
                              type="text"
                              className="bt-mono-input"
                              value={joinList(conn.allowed_chat_ids)}
                              onChange={(e) =>
                                patchConn({ allowed_chat_ids: parseTokenList(e.target.value) })
                              }
                              placeholder="-1001234567890"
                            />
                          </label>
                        )}
                        {conn.kind === 'slack' && (
                          <label className="bt-field">
                            <span>Channels</span>
                            <input
                              type="text"
                              className="bt-mono-input"
                              value={joinList(conn.channels)}
                              onChange={(e) => patchConn({ channels: parseTokenList(e.target.value) })}
                              placeholder="C01234567, #eng-triage"
                            />
                          </label>
                        )}
                        {conn.kind === 'discord' && (
                          <label className="bt-field">
                            <span>Channel ids</span>
                            <input
                              type="text"
                              className="bt-mono-input"
                              value={joinList(conn.channel_ids)}
                              onChange={(e) =>
                                patchConn({ channel_ids: parseTokenList(e.target.value) })
                              }
                              placeholder="123456789012345678"
                            />
                          </label>
                        )}
                        {conn.kind === 'github' && (
                          <>
                            <label className="bt-field">
                              <span>Repositories</span>
                              <input
                                type="text"
                                className="bt-mono-input"
                                value={joinList(conn.repositories)}
                                onChange={(e) =>
                                  patchConn({ repositories: parseTokenList(e.target.value) })
                                }
                                placeholder="org/repo-a, org/repo-b"
                              />
                            </label>
                            <label className="bt-field">
                              <span>Events</span>
                              <input
                                type="text"
                                className="bt-mono-input"
                                value={joinList(conn.events)}
                                onChange={(e) => patchConn({ events: parseTokenList(e.target.value) })}
                                placeholder="pull_request, issue_comment"
                              />
                            </label>
                          </>
                        )}
                        {conn.kind === 'linear' && (
                          <>
                            <label className="bt-field">
                              <span>Team keys</span>
                              <input
                                type="text"
                                className="bt-mono-input"
                                value={joinList(conn.team_keys)}
                                onChange={(e) =>
                                  patchConn({ team_keys: parseTokenList(e.target.value) })
                                }
                                placeholder="ENG, OPS"
                              />
                            </label>
                            <label className="bt-field">
                              <span>Trigger label</span>
                              <input
                                type="text"
                                value={conn.trigger_label ?? ''}
                                onChange={(e) => patchConn({ trigger_label: e.target.value })}
                                placeholder="triage-bot"
                              />
                            </label>
                          </>
                        )}
                        {conn.kind === 'webhook' && (
                          <label className="bt-field">
                            <span>Event filters</span>
                            <input
                              type="text"
                              className="bt-mono-input"
                              value={joinList(conn.event_filters)}
                              onChange={(e) =>
                                patchConn({ event_filters: parseTokenList(e.target.value) })
                              }
                              placeholder="deploy.*, check_run.completed"
                            />
                          </label>
                        )}
                      </div>

                      {conn.kind === 'google' && (
                        <div className="bt-toggle-row">
                          <label>
                            <Toggle
                              checked={Boolean(conn.gmail_enabled)}
                              onChange={() => patchConn({ gmail_enabled: !conn.gmail_enabled })}
                              label="Enable Gmail"
                            />
                            Gmail
                          </label>
                          <label>
                            <Toggle
                              checked={Boolean(conn.calendar_enabled)}
                              onChange={() =>
                                patchConn({ calendar_enabled: !conn.calendar_enabled })
                              }
                              label="Enable Calendar"
                            />
                            Calendar
                          </label>
                          <label>
                            <Toggle
                              checked={Boolean(conn.drive_enabled)}
                              onChange={() => patchConn({ drive_enabled: !conn.drive_enabled })}
                              label="Enable Drive"
                            />
                            Drive
                          </label>
                        </div>
                      )}

                      {cardErr && !spec.refFields.some((r) => (conn[r.key] ?? '').trim().length > 0 && validateKeychainRef(`${spec.kind}.${r.key}`, conn[r.key])) && (
                        <span className="bt-field-err">{cardErr}</span>
                      )}
                    </section>
                  )
                })
              )}
            </div>
          )}

          {tab === 'acl' && (
            <div className="bt-form-stack">
              <p className="bt-section-hint">
                Access fails closed: only listed owners and allowlisted requesters can trigger this
                bot. Deny rules always win.
              </p>

              <section className="bt-subcard">
                <header className="bt-subcard-head">
                  <strong>Owner identities</strong>
                </header>
                <div className="bt-inline-add">
                  <button
                    ref={ownerConnBtnRef}
                    type="button"
                    className="bt-btn bt-btn--sm"
                    data-picker="bot-owner-conn"
                    aria-haspopup="listbox"
                    aria-expanded={picker === 'owner-conn'}
                    onClick={() => setPicker(picker === 'owner-conn' ? null : 'owner-conn')}
                  >
                    {connectorLabel(ownerConn)}
                    <CaretDown size={11} aria-hidden="true" />
                  </button>
                  <input
                    type="text"
                    className="bt-mono-input"
                    value={ownerReqId}
                    onChange={(e) => setOwnerReqId(e.target.value)}
                    placeholder="@handle or external user id"
                    aria-label="Owner external identity"
                  />
                  <button
                    type="button"
                    className="bt-btn bt-btn--sm"
                    disabled={!ownerReqId.trim()}
                    onClick={() => {
                      updateAcl(addOwnerIdentity(draft.acl, ownerConn, ownerReqId))
                      setOwnerReqId('')
                    }}
                  >
                    Add
                  </button>
                </div>
                {(draft.acl?.owner_identities ?? []).length > 0 && (
                  <div className="bt-chip-list">
                    {draft.acl.owner_identities.map((entry) => (
                      <span
                        key={`${entry.connector}:${entry.requester_id}`}
                        className="bt-chip bt-chip--removable"
                      >
                        {connectorLabel(entry.connector)}: {entry.requester_id}
                        <button
                          type="button"
                          aria-label={`Remove owner ${entry.requester_id} on ${connectorLabel(entry.connector)}`}
                          onClick={() =>
                            updateAcl(
                              removeOwnerIdentity(draft.acl, entry.connector, entry.requester_id),
                            )
                          }
                        >
                          <X size={10} weight="bold" />
                        </button>
                      </span>
                    ))}
                  </div>
                )}
              </section>

              <div className="bt-section-bar">
                <span className="bt-field-label">Connector allowlists</span>
                {addableAclSpecs.length > 0 && (
                  <button
                    ref={addAclBtnRef}
                    type="button"
                    className="bt-btn bt-btn--sm"
                    data-picker="bot-add-acl"
                    aria-haspopup="listbox"
                    aria-expanded={picker === 'add-acl'}
                    onClick={() => setPicker(picker === 'add-acl' ? null : 'add-acl')}
                  >
                    <Plus size={13} weight="bold" aria-hidden="true" />
                    Add rule
                    <CaretDown size={11} aria-hidden="true" />
                  </button>
                )}
              </div>

              {aclRules.length === 0 ? (
                <p className="bt-quiet-line">No connector rules yet. Only listed owners may trigger turns.</p>
              ) : (
                aclRules.map((rule) => {
                  const patchRule = (patch) =>
                    updateAcl(upsertConnectorAcl(draft.acl, { ...rule, ...patch }))
                  return (
                    <section key={rule.connector} className="bt-subcard">
                      <header className="bt-subcard-head">
                        <strong>{connectorLabel(rule.connector)}</strong>
                        <div className="bt-subcard-actions">
                          <label className="bt-inline-toggle">
                            <Toggle
                              checked={Boolean(rule.allow_all_authenticated)}
                              onChange={() =>
                                patchRule({ allow_all_authenticated: !rule.allow_all_authenticated })
                              }
                              label={`Allow all authenticated requesters on ${connectorLabel(rule.connector)}`}
                            />
                            <span>Allow all authenticated</span>
                          </label>
                          <button
                            type="button"
                            className="bt-icon-btn bt-icon-btn--danger"
                            onClick={() => updateAcl(removeConnectorAcl(draft.acl, rule.connector))}
                            aria-label={`Remove ${connectorLabel(rule.connector)} ACL rule`}
                          >
                            <TrashSimple size={14} />
                          </button>
                        </div>
                      </header>
                      <div className="bt-form-grid">
                        <label className="bt-field">
                          <span>Allowed requesters</span>
                          <input
                            type="text"
                            className="bt-mono-input"
                            value={joinList(rule.allowed_requesters)}
                            onChange={(e) =>
                              patchRule({ allowed_requesters: parseTokenList(e.target.value) })
                            }
                            placeholder="@alice, @bob"
                          />
                        </label>
                        <label className="bt-field">
                          <span>Denied requesters</span>
                          <input
                            type="text"
                            className="bt-mono-input"
                            value={joinList(rule.denied_requesters)}
                            onChange={(e) =>
                              patchRule({ denied_requesters: parseTokenList(e.target.value) })
                            }
                            placeholder="@spam-bot"
                          />
                        </label>
                        <label className="bt-field">
                          <span>Allowed channels / repos</span>
                          <input
                            type="text"
                            className="bt-mono-input"
                            value={joinList(rule.allowed_channels)}
                            onChange={(e) =>
                              patchRule({ allowed_channels: parseTokenList(e.target.value) })
                            }
                            placeholder="org/repo, #eng"
                          />
                        </label>
                        <label className="bt-field">
                          <span>Allowed events</span>
                          <input
                            type="text"
                            className="bt-mono-input"
                            value={joinList(rule.allowed_events)}
                            onChange={(e) =>
                              patchRule({ allowed_events: parseTokenList(e.target.value) })
                            }
                            placeholder="pull_request.*, issues.opened"
                          />
                        </label>
                      </div>
                    </section>
                  )
                })
              )}

              <details className="bt-advanced">
                <summary>Test access rule &amp; refusal message</summary>
                <div className="bt-form-stack">
                  <label className="bt-field">
                    <span>Owner label shown in refusal message</span>
                    <input
                      type="text"
                      value={draft.acl?.owner ?? ''}
                      onChange={(e) => updateAcl({ ...draft.acl, owner: e.target.value })}
                      placeholder="Your name (optional)"
                    />
                    <span className="bt-field-note">
                      Preview: &quot;{aclOwnerHint(draft.acl)}&quot;
                    </span>
                  </label>

                  <div className="bt-test-head">
                    <span className="bt-field-label">Test requester</span>
                    <span
                      className={`bt-guard-badge bt-guard-badge--${
                        testResult?.decision === 'allowed' ? 'ok' : 'danger'
                      }`}
                    >
                      {testResult?.decision === 'allowed'
                        ? 'Allowed'
                        : `Denied (${testResult?.reason ?? 'blocked'})`}
                    </span>
                  </div>
                  <div className="bt-form-grid">
                    <div className="bt-field">
                      <span>Connector</span>
                      <button
                        ref={testConnBtnRef}
                        type="button"
                        className="dv-select"
                        data-picker="bot-test-conn"
                        aria-haspopup="listbox"
                        aria-expanded={picker === 'test-conn'}
                        onClick={() => setPicker(picker === 'test-conn' ? null : 'test-conn')}
                      >
                        <span>{connectorLabel(testReq.connector)}</span>
                        <CaretDown size={11} aria-hidden="true" />
                      </button>
                    </div>
                    <label className="bt-field">
                      <span>Requester</span>
                      <input
                        type="text"
                        className="bt-mono-input"
                        value={testReq.requester_id}
                        onChange={(e) => setTestReq({ ...testReq, requester_id: e.target.value })}
                        placeholder="@teammate"
                      />
                    </label>
                    <label className="bt-field">
                      <span>Channel / repo</span>
                      <input
                        type="text"
                        className="bt-mono-input"
                        value={testReq.channel_id}
                        onChange={(e) => setTestReq({ ...testReq, channel_id: e.target.value })}
                        placeholder="org/repo"
                      />
                    </label>
                    <label className="bt-field">
                      <span>Event</span>
                      <input
                        type="text"
                        className="bt-mono-input"
                        value={testReq.event}
                        onChange={(e) => setTestReq({ ...testReq, event: e.target.value })}
                        placeholder="pull_request.opened"
                      />
                    </label>
                  </div>
                </div>
              </details>
            </div>
          )}

          {tab === 'import' && (
            <div className="bt-form-stack">
              <p className="bt-section-hint">
                Import Orca, PandaCode, OpenClaw, or Markdown bot folders. Strips secret files and
                tokens, forces Ask for approval, and pauses imported automations.
              </p>

              <div className="bt-import-pickers">
                <input
                  ref={folderInputRef}
                  type="file"
                  multiple
                  webkitdirectory=""
                  hidden
                  onChange={(e) => {
                    handleFilesSelected(e.target.files)
                    e.target.value = ''
                  }}
                />
                <input
                  ref={filesInputRef}
                  type="file"
                  multiple
                  hidden
                  onChange={(e) => {
                    handleFilesSelected(e.target.files)
                    e.target.value = ''
                  }}
                />
                <button
                  type="button"
                  className="bt-btn bt-btn--primary"
                  onClick={() => folderInputRef.current?.click()}
                >
                  <FolderOpen size={14} aria-hidden="true" />
                  Choose bot folder
                </button>
                <button
                  type="button"
                  className="bt-btn"
                  onClick={() => filesInputRef.current?.click()}
                >
                  <UploadSimple size={14} aria-hidden="true" />
                  Pick files
                </button>
              </div>

              <details className="bt-advanced">
                <summary>Or paste SOUL.md / manifest JSON</summary>
                <div className="bt-form-stack">
                  <label className="bt-field">
                    <span>SOUL.md</span>
                    <textarea
                      className="bt-md-editor"
                      rows={4}
                      value={importPasteSoul}
                      onChange={(e) => setImportPasteSoul(e.target.value)}
                      placeholder="# Imported Bot..."
                      spellCheck={false}
                    />
                  </label>
                  <label className="bt-field">
                    <span>Manifest JSON (optional)</span>
                    <textarea
                      className="bt-md-editor"
                      rows={4}
                      value={importPasteManifest}
                      onChange={(e) => setImportPasteManifest(e.target.value)}
                      placeholder='{"name": "My Bot", "automations": []}'
                      spellCheck={false}
                    />
                  </label>
                  <div>
                    <button
                      type="button"
                      className="bt-btn bt-btn--sm"
                      disabled={!importPasteSoul.trim() && !importPasteManifest.trim()}
                      onClick={handlePreviewPaste}
                    >
                      Scan pasted content
                    </button>
                  </div>
                </div>
              </details>

              {importPreview && !importPreview.ok && (
                <p className="bt-modal-error" role="alert">
                  {importPreview.error}
                </p>
              )}

              {importPreview?.ok && (
                <section className="bt-subcard bt-import-report" aria-label="Import scan report">
                  <header className="bt-subcard-head">
                    <div>
                      <strong>{importPreview.bundle.config.name}</strong>
                      <span className="bt-handle"> @{importPreview.bundle.config.handle}</span>
                    </div>
                    <span className="bt-guard-badge bt-guard-badge--ok">
                      <ShieldCheck size={11} aria-hidden="true" />
                      Ask for approval
                    </span>
                  </header>

                  <p className="bt-section-hint">
                    {IMPORT_LAYOUT_LABELS[importPreview.detected_layout] ??
                      importPreview.detected_layout}{' '}
                    · {importPreview.automations.length} paused{' '}
                    {importPreview.automations.length === 1 ? 'automation' : 'automations'} ·{' '}
                    {importPreview.skipped.length} stripped / skipped
                  </p>

                  {importPreview.warnings.length > 0 && (
                    <ul className="bt-warn-list">
                      {importPreview.warnings.map((note, idx) => (
                        <li key={idx}>{note}</li>
                      ))}
                    </ul>
                  )}

                  {importPreview.skipped.length > 0 && (
                    <details className="bt-advanced">
                      <summary>Skipped files &amp; stripped fields ({importPreview.skipped.length})</summary>
                      <ul className="bt-warn-list">
                        {importPreview.skipped.map((item, idx) => (
                          <li key={`${item.relative_path}-${idx}`}>
                            <code>{item.relative_path}</code> - {item.detail}
                          </li>
                        ))}
                      </ul>
                    </details>
                  )}

                  <div className="bt-import-apply">
                    <button
                      type="button"
                      className="bt-btn bt-btn--primary"
                      disabled={saving}
                      onClick={applyImportAsNew}
                    >
                      {onImportComplete ? 'Import safe bot' : 'Load into draft'}
                    </button>
                  </div>
                </section>
              )}
            </div>
          )}
        </div>

        <footer className="bt-modal-foot">
          {mayBrowseTemplates && (
            <button type="button" className="bt-btn bt-btn--quiet bt-template-link" onClick={onBrowseTemplates}>
              <SquaresFour size={16} aria-hidden="true" />
              Use a template
            </button>
          )}
          <button type="button" className="bt-btn bt-btn--quiet" onClick={onClose}>
            Cancel
          </button>
          {tab !== 'import' && (
            <button
              type="button"
              className="bt-btn bt-btn--primary"
              disabled={saving || (creating && !draft.config.name.trim())}
              aria-keyshortcuts="Control+Enter Meta+Enter"
              onClick={handleSave}
            >
              {saving ? 'Saving...' : isNew ? 'Create bot' : 'Save changes'}
            </button>
          )}
        </footer>

        {picker === 'app' && (
          <PickerMenu
            label="Choose App"
            searchPlaceholder="Filter Apps..."
            compact
            items={appChoices}
            selectedId={draft.config.harness_id}
            anchor={anchorFor(appBtnRef)}
            opener={appBtnRef.current}
            renderIcon={(item) => <HarnessMark harness={item.id} size={14} />}
            onChoose={(id) => {
              if (id !== appId) {
                setCatalog(null)
                updateConfig({ harness_id: id, app_account_id: null, model: null, effort: null })
              }
              setPicker(null)
            }}
            onClose={() => setPicker(null)}
          />
        )}

        {picker === 'account' && accountChoice && (
          <PickerMenu
            label="App account"
            compact
            hideSearch={accountChoice.items.length < 6}
            items={accountChoice.items}
            selectedId={accountChoice.selected.id}
            anchor={anchorFor(accountBtnRef)}
            opener={accountBtnRef.current}
            onChoose={(id) => {
              const next = pickedAccountId(id)
              // A model belongs to the sign-in whose list it was picked from.
              if (next !== accountId) updateConfig({ app_account_id: next, model: null, effort: null })
              setPicker(null)
            }}
            onClose={() => setPicker(null)}
          />
        )}

        {picker === 'model' && (
          <PickerMenu
            label="Model"
            searchPlaceholder="Search models"
            compact
            hideSearch={!models.length}
            note={modelsFor && !listed
              ? 'Loading models…'
              : !models.length ? 'No model list is available for this App.'
                : listed.borrowed ? BORROWED_MODELS : null}
            items={[{ id: '', name: 'App default' }, ...models.map((model) => ({
              id: model.model,
              name: prettyModelName(model.display_name ?? model.model, appId),
            }))]}
            selectedId={selectedModel}
            anchor={anchorFor(modelBtnRef)}
            opener={modelBtnRef.current}
            onChoose={(id) => {
              if (id !== selectedModel) updateConfig({ model: id || null, effort: null })
              setPicker(null)
            }}
            onClose={() => setPicker(null)}
          />
        )}

        {picker === 'framework' && (
          <PickerMenu
            label="Choose framework"
            searchPlaceholder="Filter frameworks..."
            compact
            items={AGUI_FRAMEWORK_PRESETS.map((preset) => ({
              id: preset.id,
              name: preset.label,
            }))}
            selectedId={remoteFramework}
            anchor={anchorFor(frameworkBtnRef)}
            opener={frameworkBtnRef.current}
            onChoose={(id) => {
              updateRemoteBackend({ framework: id })
              setPicker(null)
            }}
            onClose={() => setPicker(null)}
          />
        )}

        {picker === 'perm' && (
          <PickerMenu
            label="Choose approval policy"
            hideSearch
            wide
            items={PERMISSION_MODES.map((m) => ({ id: m.id, name: m.label, detail: m.note }))}
            selectedId={draft.config.permission_mode}
            anchor={anchorFor(permBtnRef)}
            opener={permBtnRef.current}
            onChoose={(id) => {
              updateConfig({ permission_mode: id })
              setPicker(null)
            }}
            onClose={() => setPicker(null)}
          />
        )}

        {picker === 'add-conn' && (
          <PickerMenu
            label="Add connector"
            searchPlaceholder="Filter platforms..."
            wide
            items={CONNECTOR_SPECS.map((s) => ({ id: s.kind, name: s.label, detail: s.summary }))}
            anchor={anchorFor(addConnBtnRef)}
            opener={addConnBtnRef.current}
            onChoose={(id) => {
              const spec = connectorSpec(id)
              if (spec) {
                const entry = spec.defaults()
                if (spec.kind === 'webhook') {
                  const used = new Set(connectorList.filter((c) => c.kind === 'webhook').map((c) => c.id))
                  let suffix = 1
                  while (used.has(entry.id)) {
                    suffix += 1
                    entry.id = `custom-hook-${suffix}`
                  }
                }
                updateConnectors([...connectorList, entry])
              }
              setPicker(null)
            }}
            onClose={() => setPicker(null)}
          />
        )}

        {picker === 'owner-conn' && (
          <PickerMenu
            label="Owner connector"
            hideSearch
            items={CONNECTOR_SPECS.map((s) => ({ id: s.kind, name: s.label }))}
            selectedId={ownerConn}
            anchor={anchorFor(ownerConnBtnRef)}
            opener={ownerConnBtnRef.current}
            onChoose={(id) => {
              setOwnerConn(id)
              setPicker(null)
            }}
            onClose={() => setPicker(null)}
          />
        )}

        {picker === 'add-acl' && (
          <PickerMenu
            label="Add connector allowlist"
            hideSearch
            items={addableAclSpecs.map((s) => ({ id: s.kind, name: s.label }))}
            anchor={anchorFor(addAclBtnRef)}
            opener={addAclBtnRef.current}
            onChoose={(id) => {
              updateAcl(upsertConnectorAcl(draft.acl, createConnectorAcl(id)))
              setPicker(null)
            }}
            onClose={() => setPicker(null)}
          />
        )}

        {picker === 'test-conn' && (
          <PickerMenu
            label="Test connector"
            hideSearch
            items={CONNECTOR_SPECS.map((s) => ({ id: s.kind, name: s.label }))}
            selectedId={testReq.connector}
            anchor={anchorFor(testConnBtnRef)}
            opener={testConnBtnRef.current}
            onChoose={(id) => {
              setTestReq({ ...testReq, connector: id })
              setPicker(null)
            }}
            onClose={() => setPicker(null)}
          />
        )}
      </div>
    </div>
  )
}
