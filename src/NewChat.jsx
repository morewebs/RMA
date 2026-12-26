import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { ArrowRight, ArrowsClockwise, ArrowUp, CaretDown, CaretRight, DotsThreeVertical, GitBranch, Lightning, PencilSimple, Plus, SlidersHorizontal, Star, TrashSimple, UserCircle, X } from '@phosphor-icons/react'
import ContextMenu from './ContextMenu.jsx'
import PickerMenu from './PickerMenu.jsx'
import ProjectPicker from './ProjectPicker.jsx'
import { rememberComposer } from './workspace-motion.js'
import { usePrivacyMode } from './privacy.js'
import { useHint, useModelSwitches, usePaletteSource, useShortcut } from './keyboard.jsx'
import FolderPickerModal from './FolderPickerModal.jsx'
import { defaultMachine, machinePickerItems, platformLabel, signedIn } from './cloud.js'
import { HarnessMark } from './brand-marks.jsx'
import SignInModal from './SignInModal.jsx'
import HarnessManagerModal from './HarnessManagerModal.jsx'
import { ChatGPTUsageLink } from './AppAccounts.jsx'
import ModelPicker from './models/ModelPicker.jsx'
import AddModels from './models/AddModels.jsx'
import { isChatGpt, openingModel, startingApp, voiceOnly } from './models/connections.js'
import {
  APP_SOURCE, connectedModelName, connectionOf, chatStart, defaultConnection, modelChoices, modelSections,
  sourceProblem, startOffer, takesConnections, typedModel,
} from './models/model-sections.js'
import { NEEDS_NEWER_RMA } from './models/connections-cache.js'
import { useConsole } from './state/console.jsx'
import { appTag, harnessLabel } from './harness-names.js'
import { findModel, modelDisplayName, prettyModelName } from './model-display.js'
import { permissionModeItems, permissionModeLabel, resolvePermissionWord } from './permission-modes.js'
import { EffortLabel, EffortSlider, effortLabel } from './EffortPicker.jsx'
import { relativeTime } from './relative-time.js'
import { modelMaker } from './model-maker.js'
import { ModelMark } from './model-marks.jsx'
import { SIGNIN_HARNESSES, pickable, selectedAppUpdate } from './harness-manager.js'
import {
  goneWords, loadStart, onStartChanged, rememberLast, resolveStart, startWithLast, startWithSetup, tellGone,
} from './new-chat-start.js'
import { loadPermission, movedPermission, rememberPermission, startingPermission } from './last-permission.js'
import { loadWorktreeChoice, saveWorktreeChoice } from './worktree-choice.js'
import { readCatalog } from './catalog-read.js'

// The composer's line while the model list has not loaded: the picker is
// missing because the read failed, not because the App has no models, and
// the read keeps asking until it answers.
const MODELS_DID_NOT_LOAD = 'The model list did not load yet. Trying again…'
const ACCOUNT_NOT_SAVED = 'The App account is not part of this setup, because it belongs to another machine.'
import {
  NAME_LIMIT,
  loadPresets,
  onPresetsChanged,
  presetFromState,
  presetSummary,
  removePreset,
  replacePreset,
  settlePreset,
  storePresets,
  suggestedPresetName,
} from './presets.js'
import { folderless, projectName } from './projects.js'
import { carrySetup, restoreFromCatalog, selectCatalogModel } from './harness-carry.js'
import { keepLine, keepSelection } from './composer-selection.js'
import { clashes } from './plugins.js'
import { composerOpener } from './composer-controls.js'
import { usePickerDismissal } from './use-picker-dismissal.js'
import { useComposerMenus } from './useComposerMenus.jsx'
import { ComposerStart } from './SlashMenu.jsx'
import { mentionedChats, ownCommands, takeCommands } from './composer-menus.js'
import { ACTION_TARGETS, refusalFor } from './slash-actions.js'
import { HelpModal } from './SlashDialogs.jsx'
import { requestApp } from './app-requests.js'
import { openPopup } from './popups.js'
import { claimInserter, advanceComposerDraft, inserterKey } from './composer-insert.js'
import { noteUnanswered, sendOnce } from './send-again.js'
import { earlyChat, earlySource, useEarlyChat } from './early-start.js'
import { scopedComposerKey } from './composer-scope.js'
import { useComposerDraft } from './useComposerDraft.js'
import { composerDrafts } from './composer-drafts.js'
import { draftApp, draftChoices } from './draft-choices.js'
import { keptPlaces } from './kept-place.js'
import { answerRequest, chatOrigin, openRequest, openingChoices } from './new-chat-opening.js'
import ComposerOptions from './ComposerOptions.jsx'
import PermissionIcon, { permissionPickerIcon } from './PermissionIcon.jsx'
import { recoverDraft } from './composer-recovery.js'
import { chatMade, tellDaemon } from './browser-share.js'
import { useCompactComposer, usePhoneLayout } from './phone-layout.js'
import { attachments, moveAttachments, removeAttachment, setFocusedComposer } from './attachments.js'
import { AttachmentChips, useAttachInput, useAttachments } from './ComposerAttachments.jsx'
import { outgoing, outgoingOrThrow, takesNoPictures, takesPictures } from './composer-attachments.js'
import ComponentBoundary from './ComponentBoundary.jsx'
import PluginComposerButtons from './PluginComposerButtons.jsx'
import { allowsIntegrations } from './integration-mode.js'
import './newchat.css'
import './composer.css'
import { consoleError, errorCopy } from './error-copy.js'
import { mobileHomeState } from './mobile-home.js'
import {
  BORROWED_MODELS, CHATGPT_PLAN, accountChoice, asksForAccountChoice, accountModels, accountScope, accountSupport, pickedAccountId,
  rememberAppAccount, rememberedAppAccount, setupAccount, setupAccountFits, wantedAccount, wantedAccountWords,
} from './app-accounts.js'
import { hasTauri, isMobile } from './platform.js'
import { useAppAccounts } from './use-app-accounts.js'
import { useBack } from './use-back.js'

function ProjectMark({ assigned }) {
  return (
    <svg className="nc-destination-mark" width="16" height="16" viewBox="0 0 16 16" fill="none"
      stroke="currentColor" strokeWidth="1.25" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M2 5a1.5 1.5 0 0 1 1.5-1.5h2.7l1.5 1.7h4.8A1.5 1.5 0 0 1 14 6.7v5a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 11.7Z" />
      {assigned && <path className="nc-project-inset" d="M5 9.25h4.5" />}
    </svg>
  )
}

function ComputerMark({ status }) {
  return (
    <svg className="nc-destination-mark" width="16" height="16" viewBox="0 0 16 16" fill="none"
      stroke="currentColor" strokeWidth="1.25" strokeLinecap="round" strokeLinejoin="round"
      role="img" aria-label={{ online: 'Online', offline: 'Offline', waiting: 'Connection not confirmed' }[status]}>
      <rect x="1.75" y="2.5" width="12.5" height="8.5" rx="1.75" />
      <path d="M8 11v2.5M5.25 13.5h5.5" />
      {status === 'waiting'
        ? <path className="nc-computer-lamp" data-status={status} d="M9.5 7h2.5" />
        : <circle className="nc-computer-lamp" data-status={status} cx="10.75" cy="7" r="1.4" />}
    </svg>
  )
}

const EMPTY_PROJECTS = []

const hasDraft = (key) => composerDrafts.read(key) !== '' || attachments(key).length > 0

/** The page, opened again when Settings changes what new chats start with over an empty one. */
export default function NewChat(props) {
  const composerKey = scopedComposerKey('new', props.composerScope)
  const [opened, setOpened] = useState({ count: 0, place: null })
  const place = useRef(null)
  useEffect(() => onStartChanged((_, { reopen }) => {
    if (reopen && !hasDraft(composerKey)) setOpened(({ count }) => ({ count: count + 1, place: place.current }))
  }), [composerKey])
  return <NewChatPage key={opened.count} {...props} placeRef={place} reopenedAt={opened.place} />
}

function NewChatPage({
  onUsageAccount,
  onOpen,
  mode = 'local',
  web = false,
  paired = false,
  machinesOnly = false,
  defaultTarget = null,
  lockedTarget = null,
  addProjectOpen = false,
  onAddProjectDone,
  presetProject: offeredProject = null,
  setupSeed: offeredSeed = null,
  focused = true,
  onOpenPlugins = null,
  topRight = null,
  composerScope = null,
  bootDraft = null,
  compact: splitCompact = false,
  placeRef,
  // Where the page was when it opened again under Settings, which keeps the focus.
  reopenedAt = null,
}) {
  const phone = usePhoneLayout()
  const viewRef = useRef(null)
  const narrowComposer = useCompactComposer(viewRef)
  const compact = !phone && (splitCompact || narrowComposer)
  const composerKey = scopedComposerKey('new', composerScope)
  const privacy = usePrivacyMode()
  const {
    connection, capabilities, capabilitiesByDevice, chats, sessions, createChat, modelsFor, connectionsFor, refreshConnections,
    connectionsState, refreshModels, devices, thisDevice, machines, updateHarness,
    capabilitiesFor, apiFor, projects, addProject, plugins, cloud, renameChat, devicesAnswered,
  } = useConsole()
  // Plugins of one name both on: said here too, where chats start.
  const clashing = !paired ? clashes(plugins?.installed) : []
  // What new chats start with, as it was when this page opened.
  const [newChats] = useState(() => ({ start: loadStart(), setups: loadPresets(), permissions: loadPermission() }))
  const [opening] = useState(() => {
    const drafted = hasDraft(composerKey)
    const seed = openRequest(offeredSeed, { drafted })
    const shortcut = openRequest(offeredProject, { once: true })
    const cloudHere = mode === 'cloud'
    const home = web ? defaultTarget : null
    return {
      passed: [offeredSeed, offeredProject].filter((request) => request && request !== seed && request !== shortcut)
        .map((request) => request.nonce),
      ...openingChoices({
        cloud: cloudHere, home, seed, shortcut,
        draft: drafted ? draftChoices.read(composerKey) : null,
        // The chat on screen still holds the inserter while this page replaces it.
        origin: reopenedAt ?? keptPlaces.read(composerKey) ?? chatOrigin({
          composer: inserterKey(), chats, sessions, projects, thisDevice, cloud: cloudHere, home,
        }),
        // In Cloud the machine, and so its Apps, are not settled yet.
        start: resolveStart({ ...newChats, apps: cloudHere ? null : capabilities?.harnesses?.filter(pickable) ?? null }),
      }),
    }
  })
  const passed = (request) => Boolean(request) && opening.passed.includes(request.nonce)
  const setupSeed = passed(offeredSeed) ? null : offeredSeed
  const presetProject = passed(offeredProject) ? null : offeredProject
  useEffect(() => { answerRequest(setupSeed) }, [setupSeed?.nonce])
  useEffect(() => { answerRequest(presetProject) }, [presetProject?.nonce])
  // In Cloud a chat can run on this computer or one of the account's
  // machines; in Local it always runs here.
  const [draftTarget, setTarget] = useState(opening.target)
  const target = lockedTarget ?? draftTarget
  const [botTarget, setBotTarget] = useState(() =>
    !paired && setupSeed?.botId
      ? {
          id: setupSeed.botId,
          name: setupSeed.botName ?? setupSeed.botId,
          deviceId: setupSeed.target ?? null,
          participantBotIds: Array.isArray(setupSeed.participantBotIds) ? setupSeed.participantBotIds : null,
          groupName: setupSeed.groupName ?? null,
        }
      : paired ? null : opening.bot,
  )
  useEffect(() => {
    if (!paired && setupSeed?.botId) {
      setBotTarget({
        id: setupSeed.botId,
        name: setupSeed.botName ?? setupSeed.botId,
        deviceId: setupSeed.target ?? null,
        participantBotIds: Array.isArray(setupSeed.participantBotIds) ? setupSeed.participantBotIds : null,
        groupName: setupSeed.groupName ?? null,
      })
    } else if (setupSeed?.nonce || paired) {
      setBotTarget(null)
    }
  }, [paired, setupSeed?.nonce, setupSeed?.botId, setupSeed?.botName, setupSeed?.target, setupSeed?.participantBotIds, setupSeed?.groupName])
  useEffect(() => {
    if (paired) { setBotTarget(null); return }
    setBotTarget((current) => {
      if (!current?.deviceId || current.deviceId === target) return current
      return null
    })
  }, [paired, target])

  const [targetInventory, setTargetInventory] = useState(null)
  const [targetRevision, setTargetRevision] = useState(0)
  const targetCaps = (targetInventory?.deviceId === target ? targetInventory?.capabilities : null)
    ?? (web && target ? capabilitiesByDevice?.[target] : null)
  const [picking, setPicking] = useState(false)
  const [addProjectError, setAddProjectError] = useState(null)
  const cloudMode = mode === 'cloud'
  // A phone runs no chats: its list is the machines alone.
  const unscopedMachineOptions = cloudMode
    ? machinePickerItems(devices, thisDevice, { phone: phone || machinesOnly })
    : []
  const machineOptions = lockedTarget ? unscopedMachineOptions.filter((device) => device.id === lockedTarget) : unscopedMachineOptions
  const targetItem = machineOptions.find((m) => m.id === target) ?? null
  const targetOffline = Boolean(target && targetItem && !targetItem.online)
  const needsMachine = cloudMode && (phone || machinesOnly)
  const missingMachine = cloudMode && !targetItem && (needsMachine || Boolean(target))
  const machineStatus = targetOffline ? 'offline'
    : connection.state !== 'connected' || missingMachine ? 'waiting' : 'online'
  // The setups this person saved, read once at mount: a local storage read.
  // One saved or starred while this screen is already on screen (a second
  // pane, the palette, Settings) arrives on presets.js's own channel instead.
  const [presets, setPresets] = useState(() => loadPresets())
  useEffect(() => onPresetsChanged((list) => setPresets(list)), [])
  const [starred, setStarred] = useState(newChats.start.setupId)
  useEffect(() => onStartChanged(({ setupId }) => setStarred(setupId)), [])
  // Said once, when what new chats should start with is gone.
  const [goneNote, setGoneNote] = useState(null)
  // The preset waiting for a harness switch to finish: its slots can only
  // be settled once the new harness has answered with its model list.
  const pendingPreset = useRef(opening.pending)
  // A choice made by hand meanwhile ends that wait.
  const chosenByHand = () => { if (pendingPreset.current?.starts) pendingPreset.current = null }
  const [askedAccount, setAskedAccount] = useState(opening.account)
  // A saved setup that no longer matches this machine settles to what is available here
  // without narrating the difference: the founder's call, and the right one. The two
  // notes below stay, because they are about the chat in front of you rather than about
  // a comparison with something else.
  // The chip being renamed in place: { id: 'new' | preset id, draft }.
  // 'new' is the Save chip before it becomes a preset.
  const [presetEditing, setPresetEditing] = useState(null)
  // The chip whose action menu is open: { id, anchor }.
  const [presetMenu, setPresetMenu] = useState(null)
  const [text, setText, captureDraft] = useComposerDraft(composerKey)
  const [optionsOpen, setOptionsOpen] = useState(false)
  const optionsAnchors = useRef([])
  const presetsListRef = useRef(null)
  const [presetFades, setPresetFades] = useState({ left: false, right: false })
  // Fade only the edge that still hides more chips, so the cut-off chip reads as
  // a scroll continuation rather than a broken pill. The rest state is unfaded.
  useEffect(() => {
    const list = presetsListRef.current
    if (!list) return
    const sync = () => {
      const max = list.scrollWidth - list.clientWidth
      const left = list.scrollLeft > 0.5
      const right = max - list.scrollLeft > 0.5
      setPresetFades((prev) => (prev.left === left && prev.right === right ? prev : { left, right }))
    }
    sync()
    list.addEventListener('scroll', sync, { passive: true })
    const observer = new ResizeObserver(sync)
    observer.observe(list)
    return () => {
      list.removeEventListener('scroll', sync)
      observer.disconnect()
    }
  }, [presets, phone, optionsOpen, presetEditing])
  // A wheel over the saved-setup chips scrolls the row sideways, not the page:
  // the row is one line with its own horizontal scroll, and a mouse wheel only
  // has a vertical delta. Trackpad sideways scrolls pass through unchanged.
  useEffect(() => {
    const list = presetsListRef.current
    if (!list) return
    let target = null
    let frame = 0
    let last = 0
    const still = () => window.matchMedia?.('(prefers-reduced-motion: reduce)').matches
      || document.documentElement.hasAttribute('data-reduce-motion')
    const clamp = (value, max) => Math.min(max, Math.max(0, value))
    const tick = (now) => {
      const max = list.scrollWidth - list.clientWidth
      const goal = clamp(target ?? list.scrollLeft, max)
      const gap = goal - list.scrollLeft
      const dt = last ? Math.min(64, now - last) : 16
      last = now
      const step = gap * (1 - Math.exp(-dt / 85))
      // Scroll positions round to whole pixels here, so a sub-pixel step can
      // round back to where the row already is and leave it short of the goal.
      if (still() || Math.abs(gap) < 0.5 || Math.abs(step) < 1) {
        list.scrollLeft = goal
        frame = 0
        target = null
        return
      }
      list.scrollLeft += step
      frame = requestAnimationFrame(tick)
    }
    const onWheel = (event) => {
      if (event.ctrlKey) return
      const scale = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? list.clientWidth : 1
      const raw = Math.abs(event.deltaX) > Math.abs(event.deltaY) ? event.deltaX : event.deltaY
      const delta = raw * scale
      const max = list.scrollWidth - list.clientWidth
      if (!delta || max <= 0) return
      const base = still() ? list.scrollLeft : target ?? list.scrollLeft
      const next = clamp(base + delta, max)
      if (next === list.scrollLeft && next === base) return
      event.preventDefault()
      if (still()) {
        if (frame) cancelAnimationFrame(frame)
        frame = 0
        target = null
        list.scrollLeft = next
        return
      }
      target = next
      if (!frame) {
        last = 0
        frame = requestAnimationFrame(tick)
      }
    }
    list.addEventListener('wheel', onWheel, { passive: false })
    return () => {
      list.removeEventListener('wheel', onWheel)
      if (frame) cancelAnimationFrame(frame)
    }
  }, [phone, optionsOpen])
  const showPhoneOptions = (open) => {
    const view = boxRef.current?.closest('.newchat')
    if (view && !window.matchMedia('(prefers-reduced-motion: reduce)').matches
        && !document.documentElement.hasAttribute('data-reduce-motion')) {
      optionsAnchors.current = [...view.querySelectorAll('.nc-welcome > *, .nc-above, .nc-under, .nc-box > textarea')]
        .map(node => ({ node, top: node.getBoundingClientRect().top }))
    }
    setOptionsOpen(open)
  }
  useBack(phone && optionsOpen, () => showPhoneOptions(false))
  // The project the chat runs in: one of the registered projects, or
  // null - a chat that belongs to no project and runs in the home folder.
  const [projectId, setProjectId] = useState(opening.projectId)
  const pendingWorkspace = useRef(opening.workspace)
  const [picker, setPicker] = useState(null)
  const { exiting, cancelExit, dismiss } = usePickerDismissal(setPicker)
  const harnessLeaving = exiting === 'harness'
  const modelClosing = exiting === 'model'
  const permissionLeaving = exiting === 'permission'
  const effortLeaving = exiting === 'effort'
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  const [showHelp, setShowHelp] = useState(false)
  const [harness, setHarness] = useState(opening.harness)
  const [model, setModel] = useState(opening.model)
  const [nativeModels, setModels] = useState([])
  const [nativeModelsPending, setModelsPending] = useState(true)
  const [accountCatalog, setAccountCatalog] = useState(null)
  // The model menu's own capture: a refresh in flight, and the daemon's
  // sentence when it refused or failed, both read by the footer.
  const [catalogRefreshing, setCatalogRefreshing] = useState(false)
  const [catalogError, setCatalogError] = useState(null)
  // Where this chat's model comes from: null until it is settled (the App's
  // default then applies), 'app' for the App's own, or a connection's id. The
  // ref is for the catalog answers below, which can land after a pick.
  const [source, setSourceState] = useState(opening.source)
  const sourceRef = useRef(opening.source)
  const setSource = (next) => {
    sourceRef.current = next
    setSourceState(next)
  }
  const [addingModels, setAddingModels] = useState(false)
  const [customDraft, setCustomDraft] = useState('')
  const [fast, setFast] = useState(opening.fast)
  // Start the chat in a new git worktree of its folder. Remembered on this
  // device; offered only when the folder is in a git repository.
  const [worktree, setWorktree] = useState(loadWorktreeChoice)
  const [inGit, setInGit] = useState(false)
  const [signInFor, setSignInFor] = useState(null)
  const [managingHarnesses, setManagingHarnesses] = useState(false)
  const [dismissedUpdates, setDismissedUpdates] = useState(() => {
    try {
      const saved = sessionStorage.getItem('openremote-dismissed-app-updates')
      const parsed = saved ? JSON.parse(saved) : []
      return new Set(Array.isArray(parsed) ? parsed : [])
    } catch {
      return new Set()
    }
  })
  const [appUpdateState, setAppUpdateState] = useState(null)

  // On a phone a chat always runs on a machine: the first online one until
  // the user picks another.
  const firstMachine = defaultMachine(machineOptions)?.id ?? null

  // A browser has no computer of its own in Cloud: the chosen machine is the
  // target from the first frame, and the picker lists machines only.
  useEffect(() => {
    if (!machinesOnly || !defaultTarget || target) return
    if (machineOptions.some((m) => m.id === defaultTarget)) setTarget(defaultTarget)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [machinesOnly, defaultTarget, target, devices])

  // The sidebar's + opens the same Add project flow the home screen's
  // button opens - one way in, whichever surface asked. Never open a folder
  // picker against an absent or offline target (which on a phone would point
  // at the phone's own filesystem instead of a machine).
  useEffect(() => {
    if (!addProjectOpen) return
    if (missingMachine || targetOffline || connection.state !== 'connected') {
      setAddProjectError(
        targetOffline && targetItem
          ? `${targetItem.name} is offline. Choose an online machine to add a project.`
          : 'Choose an online machine to add a project.',
      )
      onAddProjectDone?.()
      return
    }
    setAddProjectError(null)
    setPicking(true)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [addProjectOpen])

  // The command palette's project row: New chat, already in that project.
  // A phone's project shortcut also supplies the machine that owns it.
  useEffect(() => {
    if (!presetProject) return
    setTarget(cloudMode ? presetProject.target ?? null : null)
    setProjectId(presetProject.id)
    // Straight to typing: the project is chosen, the message is next.
    requestAnimationFrame(() => inputRef.current?.focus())
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [presetProject?.nonce])

  // "New chat with this setup": the seed waits in the preset slot, because
  // both a saved preset and a setup copied from a chat have to be settled
  // against the model list the harness answers with a moment later (the
  // settlePreset branch below). The nonce makes a second press apply again,
  // and the model effect below re-runs on it so a same-harness seed is settled
  // too, rather than waiting for a fetch that would never come.
  // The one the page opened with is in its first state already.
  const seedApplied = useRef(setupSeed?.nonce ?? null)
  useEffect(() => {
    if (setupSeed?.nonce && !reopenedAt) requestAnimationFrame(() => inputRef.current?.focus())
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [setupSeed?.nonce])
  useEffect(() => {
    if (!setupSeed?.nonce || seedApplied.current === setupSeed.nonce) return
    seedApplied.current = setupSeed.nonce
    pendingPreset.current = setupSeed
    setAskedAccount(setupAccount(setupSeed))
    if (cloudMode && Object.hasOwn(setupSeed, 'target')) {
      // A project belongs to one machine.
      if (setupSeed.target !== target) setProjectId(null)
      setTarget(setupSeed.target)
    }
    if (setupSeed.workspace) pendingWorkspace.current = { workspace: setupSeed.workspace, target: setupSeed.target ?? null }
    if (setupSeed.harness) setHarness(setupSeed.harness)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [setupSeed?.nonce])

  // The registered projects on the machine the chat will run on. A
  // project belongs to the machine that owns its folder, so the list
  // follows the target.
  const [targetProjectRead, setTargetProjectRead] = useState(null)
  const projectRead = targetProjectRead?.target === target ? targetProjectRead : null
  const targetProjects = projectRead?.rows ?? EMPTY_PROJECTS
  // Whether the list under the picker is the daemon's answer or the last one this window
  // had: a failed fetch used to empty it, so a machine whose relay was still coming up
  // looked like a machine with no projects, and a chat started in the home folder
  // although the machine had one.
  const projectsFailed = Boolean(projectRead?.failed)
  useEffect(() => {
    if (connection.state !== 'connected' || missingMachine || targetOffline) return
    const stop = new AbortController()
    let retry
    let delay = 2500
    async function read() {
      try {
        const rows = await apiFor(target).projects({ signal: stop.signal })
        if (stop.signal.aborted) return
        setTargetProjectRead({ target, rows: rows ?? EMPTY_PROJECTS, failed: false })
      } catch {
        if (stop.signal.aborted) return
        // Never show a different machine's projects while this one reconnects.
        setTargetProjectRead(previous => ({
          target, rows: previous?.target === target ? previous.rows : null, failed: true,
        }))
        retry = setTimeout(read, delay)
        delay = Math.min(delay * 2, 15000)
      }
    }
    void read()
    return () => {
      stop.abort()
      clearTimeout(retry)
    }
  }, [apiFor, target, missingMachine, targetOffline, connection.state, projects])

  // The mode switch keeps what still means something where the person is
  // going. A chat in Local runs on this computer, so a target machine cannot
  // survive the trip back - but the project can, and a glance at Cloud must
  // not cost either of them. What is dropped is named once, here, rather than
  // vanishing from the row.
  const [selectionNote, setSelectionNote] = useState(() => keepLine(opening.dropped))
  const previousMode = useRef(mode)
  useEffect(() => {
    // On mount a shortcut or copied setup owns the selection. Applying this
    // effect to that first render can overwrite the shortcut's project.
    if (previousMode.current === mode) return
    previousMode.current = mode
    const { kept, dropped } = keepSelection(
      { projectId, target },
      {
        mode,
        // Cloud's device list arrives on the cloud poll: until the cloud state
        // itself has answered, the list is unknown (null), not empty, and a
        // machine the person chose is kept rather than declared lost. Local
        // offers no machine choice at all.
        machines: cloudMode ? (cloud == null ? null : machineOptions) : [],
        // In Cloud the project list belongs to the target and is read after
        // the switch: unknown, so the pick is kept and the row resolves.
        projects: cloudMode ? null : projects,
      },
    )
    setTarget(kept.target)
    setProjectId(kept.projectId)
    setSelectionNote(keepLine(dropped))
    // Only a mode change runs this: the lists arriving later must not reset a
    // choice the person has since made.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [mode])

  // Run after the mode's selection carry. On a home reopened with devices
  // already loaded, that carry must settle before the phone chooses a machine.
  useEffect(() => {
    // A project is tied to its computer, even when the computer drops out
    // of the directory. Only an explicit machine change may drop that pick.
    if (target && projectId) return
    if (phone && cloudMode && !machineOptions.some((m) => m.id === target) && firstMachine) {
      setTarget(firstMachine)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [firstMachine, target, projectId, cloudMode, devices])

  // A machine's own harnesses, fetched when a chat aims at it. The first
  // answer can be empty or fail - the relay link is still coming up, or
  // the machine is still scanning for its harnesses - so the fetch keeps
  // trying (backing off to every 15s) until the machine reports some, and
  // starts over whenever the machine comes back online.
  const targetOnline = Boolean(targetItem?.online)
  useEffect(() => {
    let cancelled = false
    let timer = null
    let wait = 1500
    setTargetInventory(null)
    if (!target || connection.state !== 'connected' || !targetOnline) return
    const attempt = async () => {
      let caps = null
      try {
        caps = await capabilitiesFor(target)
      } catch {
        caps = null
      }
      if (cancelled) return
      if (caps) setTargetInventory({ deviceId: target, capabilities: caps })
      else if (phone) {
        setTargetInventory(current => current?.deviceId === target && current.failed
          ? current
          : { deviceId: target, failed: true })
      }
      if (!(caps?.harnesses ?? []).some((h) => h.available)) {
        timer = setTimeout(attempt, wait)
        wait = Math.min(wait * 2, 15000)
      }
    }
    attempt()
    return () => {
      cancelled = true
      clearTimeout(timer)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [target, targetOnline, connection.state, targetRevision])

  // Every harness the daemon reports, installed or not: a preset or a saved
  // default still names its harness, and a plugin's harness has a name that
  // only the daemon knows.
  const harnessList = (target ? targetCaps : needsMachine ? null : capabilities)?.harnesses ?? null
  useEffect(() => {
    const waiting = pendingWorkspace.current
    if (!waiting || target !== waiting.target) return
    const project = targetProjects.find(p => p.folders?.includes(waiting.workspace))
    if (project) { setProjectId(project.id); pendingWorkspace.current = null }
  }, [targetProjects, target, setupSeed?.nonce])
  // Only what the machine reports installed - no dead UI.
  const available = (harnessList ?? []).filter(pickable)
  const currentHarness = available.find((h) => h.id === harness)
    ?? available.find((h) => h.id === resolveStart({ ...newChats, apps: available }).harness) ?? available[0] ?? null
  const mobileStatus = phone && cloudMode ? mobileHomeState({
    machine: targetItem,
    apps: targetCaps?.harnesses ?? null,
    appsFailed: targetInventory?.deviceId === target && targetInventory?.failed,
    cloudState: cloud?.state,
    devicesAnswered,
  }) : null
  // The picked harness's own sign-in fact: a harness that isn't signed in
  // says so right here - the task is about to run on it.
  const existingUsesApiKey = currentHarness?.using_api_key === true && currentHarness.signed_in !== true
  // The connections on the machine the chat will run on. A paired phone has
  // none, and neither has a machine whose RMA is too old to answer: both keep
  // the App's own list.
  const machineModels = paired ? null : connectionsState?.(target) ?? null
  const connections = takesConnections(currentHarness?.id, machineModels?.connections) ? machineModels.connections : null
  const sharing = machineModels?.chatgptSharing ?? null
  const sourceId = connections ? connectionOf(source) : null
  const appDefault = currentHarness ? defaultConnection({ app: currentHarness.id, connections }) : null
  const accountsHere = accountSupport(currentHarness)
  const accountsUsable = !paired && accountsHere.supported
  const accountKey = accountScope(target ?? thisDevice, currentHarness?.id)
  const [accountSelection, setAccountSelection] = useState(opening.accountPick)
  const chosenHere = accountSelection?.key === accountKey
  const wanted = wantedAccount({
    asked: askedAccount,
    chosenId: chosenHere ? accountSelection.id : rememberedAppAccount(accountKey),
    app: currentHarness?.id,
    apps: available.map((app) => app.id),
    supported: accountsUsable,
    target,
    thisDevice,
  })
  const asksForAccount = wanted.from === 'setup'
  const usesConnection = Boolean(sourceId || (source === null && appDefault && !asksForAccount))
  // The account asked for cannot be used here. The chat waits for a choice,
  // because the App's existing sign-in must not take its place unasked.
  const accountLost = asksForAccount || !usesConnection ? wanted.lost : null
  const providerAccounts = Boolean(
    !paired && !usesConnection
      && accountsHere.supported && connection.state === 'connected' && !targetOffline,
  )
  const accountState = useAppAccounts(apiFor, target, providerAccounts ? currentHarness.id : null)
  const accountPickerOpen = picker?.kind === 'account' && picker.accountKey === accountKey
  const onThisComputer = target == null || target === thisDevice
  const planHere = hasTauri && !isMobile && !web && onThisComputer
  const chosenAccount = accountChoice(
    planHere ? accountState.accounts : accountState.accounts.filter((account) => account.auth_kind !== CHATGPT_PLAN),
    providerAccounts || accountLost ? wanted.id : null,
    // Where the App has no accounts it is the only choice, signed in or not.
    !accountsUsable || currentHarness?.signed_in !== false || existingUsesApiKey,
    { lost: Boolean(accountLost) },
  )
  const accountNote = chosenAccount.blocked
    ? wantedAccountWords(wanted, {
        account: accountState.accounts.find((account) => account.id === wanted.id),
        appName: harnessLabel(currentHarness),
        where: targetItem?.name ?? 'this computer',
      })
    : null
  const managedAccountId = providerAccounts ? chosenAccount.accountId : null
  const planSelected = Boolean(managedAccountId && chosenAccount.selected?.auth_kind === CHATGPT_PLAN)
  const accountCatalogKey = managedAccountId ? JSON.stringify([accountKey, managedAccountId]) : null
  const currentAccountCatalog = managedAccountId && accountCatalog?.key === accountCatalogKey ? accountCatalog : null
  const waitingForAccount = providerAccounts && accountState.loading
  const models = managedAccountId ? currentAccountCatalog?.models ?? [] : waitingForAccount ? [] : nativeModels
  const modelsPending = managedAccountId ? !currentAccountCatalog : waitingForAccount || nativeModelsPending
  // The list on screen is the existing sign-in's, because this account has none.
  const borrowedModels = currentAccountCatalog?.borrowed === true
  const planModelsBlocked = planSelected && !models.length
  useEffect(() => {
    if (focused) onUsageAccount?.({ harness: currentHarness?.id, appAccountId: managedAccountId, executor: target })
  }, [focused, onUsageAccount, currentHarness?.id, managedAccountId, target])
  const usingApiKey = existingUsesApiKey && !managedAccountId && !sourceId
  const accountsBlocked = Boolean(accountLost)
    || (providerAccounts && (accountState.loading || accountState.error || chosenAccount.blocked))
  // A connected model answers without the App's own sign-in.
  const needsSignIn = currentHarness && currentHarness.signed_in === false && !usingApiKey && !managedAccountId && !sourceId
  // Signed in from a terminal meanwhile: ask again when the user comes back.
  const looksSignedOut = Boolean(needsSignIn) && !paired && (!target || target === thisDevice)
  useEffect(() => {
    if (!looksSignedOut) return undefined
    let asked = 0
    const ask = () => {
      if (Date.now() - asked < 10_000) return
      asked = Date.now()
      // An older RMA does not know the question; the notice then stays.
      apiFor(null)?.checkApps?.().catch(() => {})
    }
    window.addEventListener('focus', ask)
    return () => window.removeEventListener('focus', ask)
  }, [looksSignedOut, apiFor])
  const reloadAppSetup = () => {
    accountState.refresh()
    if (target) setTargetRevision((revision) => revision + 1)
  }
  const openAccounts = () => {
    setPicker(null)
    setManagingHarnesses(currentHarness.id)
  }
  // An App too old for accounts may only need its update.
  const appUpdate = !paired && !targetOffline && !needsSignIn && (!accountsBlocked || accountLost === 'unsupported')
    ? selectedAppUpdate(currentHarness, dismissedUpdates, target ?? 'here')
    : null
  const appUpdateBusy = Boolean(
    appUpdate && (appUpdate.updating || (appUpdateState?.harnessId === appUpdate.id && appUpdateState.busy)),
  )
  const appUpdateError = appUpdate && appUpdateState?.harnessId === appUpdate.id ? appUpdateState.error : null
  const dismissSelectedUpdate = (key) => {
    setDismissedUpdates((prev) => {
      const next = new Set(prev)
      next.add(key)
      try {
        sessionStorage.setItem('openremote-dismissed-app-updates', JSON.stringify([...next]))
      } catch {
        /* storage unavailable */
      }
      return next
    })
  }
  const runSelectedAppUpdate = async () => {
    if (!appUpdate || appUpdateBusy || !updateHarness) return
    setAppUpdateState({ harnessId: appUpdate.id, busy: true, error: null })
    try {
      let machineId = !target ? (machines ?? []).find((entry) => entry.machine?.this_machine)?.machine?.id : null
      if (!machineId) {
        const list = await apiFor(target).machines()
        machineId = (list ?? []).find((entry) => entry.machine?.this_machine)?.machine?.id ?? null
      }
      if (!machineId) throw new Error('This machine did not return its App list.')
      await updateHarness(machineId, appUpdate.id, { deviceId: target })
      reloadAppSetup()
      setAppUpdateState(null)
    } catch (err) {
      setAppUpdateState({ harnessId: appUpdate.id, busy: false, error: errorCopy(err) })
    }
  }

  // The model slot: filled where the harness advertises, reserved
  // (not rendered) where it doesn't. Every one of these choices belongs to a
  // harness (and its catalog), so a setup that changes - a different harness,
  // a different machine - keeps what the new setup can actually carry and
  // names the rest, once, in the composer's own line. A reconnect changes
  // nothing about the setup, so it keeps everything.
  const [carryNote, setCarryNote] = useState(null)
  const setupAtMount = useRef({ harness: currentHarness?.id ?? null, target })
  const pendingCarry = useRef(null)
  // The model a list chose by itself. It belongs to that list's sign-in, so
  // unlike a person's pick it goes nowhere else.
  const pinnedModel = useRef(null)
  const droppedAtSwitch = useRef([])
  // The first run is not a switch: it is the moment the page's first choices
  // become the preselect, and the harness may still be arriving then (null -> id is
  // the capabilities landing, not the person choosing).
  const firstRun = useRef(true)
  // A draft's values, or what new chats start with, are on screen from the
  // first frame. They hold until the App they are for has answered.
  const heldFor = useRef(opening.heldFor)
  useEffect(() => {
    let cancelled = false
    const harnessId = currentHarness?.id ?? null
    const before = setupAtMount.current
    const changed = before.harness !== harnessId || before.target !== target
    // Undefined while the account cannot be told: a dropped socket or a list
    // that is still loading is not a change of account.
    const known = providerAccounts && !waitingForAccount && (chosenAccount.selected || chosenAccount.blocked)
    const account = known ? managedAccountId ?? (chosenAccount.blocked ? pickedAccountId(wanted.id) : null) : undefined
    setupAtMount.current = { harness: harnessId, target, account: account === undefined && !changed ? before.account : account }
    const changedAccount = !changed && account !== undefined && before.account !== undefined && account !== before.account
    const pickedModel = model === pinnedModel.current ? null : model
    if (firstRun.current || (before.harness == null && harnessId != null)) {
      firstRun.current = false
      pinnedModel.current = null
      if (!heldFor.current || (harnessId && harnessId !== heldFor.current)) {
        setModel(null)
        setPermission(startingPermission(currentHarness))
        setFast(false)
        if (heldFor.current) {
          setSource(null)
          setEffort(null)
        }
      }
      if (harnessId) heldFor.current = null
    } else if (heldFor.current) {
      // Still no App: a machine that is only now chosen or found takes nothing away.
    } else if (changedAccount) {
      // Another account has another list. A pick comes back if it is in there.
      setCarryNote(null)
      pinnedModel.current = null
      pendingCarry.current = pickedModel
      setModel(null)
      setFast(false)
    } else if (!changed) {
      // Reconnect, or the same setup re-asked: nothing the person chose is
      // invalid because a socket dropped. Only the catalogs are read again,
      // and choose again where nobody has.
      if (model && !pickedModel) {
        pinnedModel.current = null
        setModel(null)
      }
    } else {
      const { kept, dropped } = carrySetup(
        // A connected model means nothing to another App's catalog.
        { model: connectionOf(sourceRef.current) ? null : pickedModel, permission },
        {
          // A machine change keeps this harness's catalog: the same rows, read
          // from the other machine. A harness change has no catalog yet.
          models: before.harness === harnessId ? models : null,
          permissionModes: currentHarness?.permission_modes ?? [],
        },
      )
      setCarryNote(null)
      const also = [...(fast ? ['fast'] : []), ...(connectionOf(sourceRef.current) ? ['endpoint'] : [])]
      pinnedModel.current = null
      setModel(kept.model)
      setPermission(kept.permission
        ?? (harnessId ? movedPermission(permission, available.find((h) => h.id === before.harness), currentHarness) : null))
      pendingCarry.current = dropped.includes('model') ? pickedModel : null
      droppedAtSwitch.current = [...dropped, ...also]
      // The next App, or machine, starts on its own default. Anything less
      // than such a change (a dropped socket) keeps the pick.
      setSource(null)
      setFast(false)
    }
    if (!currentHarness) {
      setModels([])
      setModelsPending(false)
      return
    }
    if (waitingForAccount) return
    if (managedAccountId) setAccountCatalog(null)
    setModelsPending(true)
    // A read that fails is asked again (catalog-read.js) until it answers or
    // the setup changes: one failed probe used to hide the picker for as long
    // as this screen stayed open.
    const stopModels = readCatalog(
      () => accountModels({
        accountId: managedAccountId,
        support: accountsHere,
        plan: planSelected,
        own: () => apiFor(target).appAccountModels(currentHarness.id, managedAccountId),
        existing: () => modelsFor(currentHarness.id, target),
      }),
      {
        onList: (answer) => onModelList(answer.models, answer.borrowed),
        onFail: () => {
          // An unreachable daemon or a failed probe must not read as "this
          // harness has no models": the slot stays empty and the line says
          // the list did not load yet.
          if (cancelled) return
          if (managedAccountId) setAccountCatalog({ key: accountCatalogKey, models: [] })
          else setModels([])
          setModelsPending(false)
          const waiting = pendingPreset.current
          if (waiting?.source && waiting.harness === currentHarness.id) {
            // This model is its connection's, so the App's list is not needed.
            pendingPreset.current = null
            setModel(waiting.model)
            setSource(waiting.source)
            return
          }
          setCarryNote(MODELS_DID_NOT_LOAD)
        },
      },
    )
    function onModelList(list, borrowed) {
      if (!cancelled) {
        setCarryNote((note) => (note === MODELS_DID_NOT_LOAD ? null : note))
        if (managedAccountId) setAccountCatalog({ key: accountCatalogKey, models: list, borrowed })
        else setModels(list)
        setModelsPending(false)
        // The catalog is the real answer about the model: one the setup
        // change had to drop comes back if this harness carries the same row.
        // Another sign-in's list cannot answer that, or name a default.
        // Until this machine can be asked, whose list it should be is unknown.
        const foreign = borrowed || (accountsHere.supported && !paired && !usesConnection && !providerAccounts)
        const back = foreign ? null : restoreFromCatalog(pendingCarry.current, list)
        if (connectionOf(sourceRef.current) && !pendingPreset.current) {
          // The model is a connection's: this catalog has no say in it.
          pendingCarry.current = null
        } else if (back && !pendingPreset.current) {
          pendingCarry.current = null
          setModel(back)
          droppedAtSwitch.current = droppedAtSwitch.current.filter((key) => key !== 'model')
        } else if (!pendingPreset.current) {
          // Kilo's catalog has no default marker. Let its own config
          // choose the model instead of silently pinning the first row.
          setModel((current) => {
            const next = selectCatalogModel(list, current, {
              fallbackToFirst: currentHarness.id !== 'kilo',
              foreign,
            })
            if (next !== current) pinnedModel.current = next
            return next
          })
        }
        // The opening preset, or one whose chip switched the harness, is
        // settled here: this is the first moment its model and effort can
        // be checked against what the harness actually offers today. One
        // shot either way - a preset that waited for a harness that is not
        // on this computer must not fire later on a manual switch.
        const waiting = pendingPreset.current
        const harnessRows = ((target ? targetCaps : capabilities)?.harnesses ?? []).filter(pickable)
        const harnessIds = harnessRows.map((h) => h.id)
        // A cached list can answer before the switch to the setup's App has
        // rendered. That App's own list is on its way, and settles it.
        const switching = waiting && waiting.harness !== currentHarness.id && harnessIds.includes(waiting.harness)
        if (waiting?.starts && !switching) {
          settleStart(waiting, harnessRows, list, foreign)
        } else if (waiting && !switching) {
          pendingPreset.current = null
          // Which of those harnesses still have a fast mode: fast rides the
          // harness a preset was saved on, so a preset from a harness that is
          // gone must not turn it on here (presets.js settles that).
          const fastIds = harnessRows.filter((h) => h.fast_supported === true).map((h) => h.id)
          if (waiting.harness === currentHarness.id) {
            const { slots, notes } = settlePreset(waiting, {
              harnesses: harnessIds,
              fastSupported: fastIds,
              models: list,
              permissions: currentHarness.permission_modes ?? [],
              projects: targetProjects.map((p) => p.id),
              labels: presetLabels(waiting),
            })
            // A chat started from Models names its connection, whose models the
            // App's own list knows nothing about.
            pinnedModel.current = null
            setModel(waiting.source ? waiting.model : slots.model)
            if (waiting.source) setSource(waiting.source)
            else if (slots.model) setSource(APP_SOURCE)
            setEffort(slots.effort)
            // A saved setup says its own. Anything else starts with the one chosen last.
            if (slots.permission || waiting.id) setPermission(slots.permission)
            setFast(slots.fast && currentHarness.fast_supported === true)
            if (slots.projectId) setProjectId(slots.projectId)
            // The settle notes are not shown: a saved setup that no longer matches this
            // machine settles to what is available without narrating the difference.
          } else {
            // Its harness is not the one running now: the project still
            // travels, and the note says why the rest did not.
            const { slots, notes } = settlePreset(waiting, {
              harnesses: harnessIds,
              fastSupported: fastIds,
              models: [],
              permissions: [],
              projects: targetProjects.map((p) => p.id),
              labels: presetLabels(waiting),
            })
            if (slots.projectId) setProjectId(slots.projectId)
          }
        }
      }
    }
    function settleStart(waiting, apps, list, foreign) {
      const starts = resolveStart({
        ...newChats, apps, gone: waiting.gone,
        models: foreign ? null : { app: currentHarness.id, rows: list },
        sources: machineModels?.connections?.map(({ id }) => id) ?? null,
      })
      if (starts.gone && tellGone(starts.gone)) {
        setGoneNote(goneWords(starts.gone, {
          apps: harnessList, where: targetItem?.name, last: newChats.start.last,
        }))
      }
      if (starts.harness && starts.harness !== currentHarness.id) {
        // Its model is gone, and another App was used last. That one answers next.
        pendingPreset.current = { ...waiting, ...starts, projectId: waiting.projectId }
        setHarness(starts.harness)
        return
      }
      pendingPreset.current = null
      setHarness(currentHarness.id)
      const next = starts.source ? starts.model
        : selectCatalogModel(list, starts.model, { fallbackToFirst: currentHarness.id !== 'kilo', foreign })
      pinnedModel.current = next === starts.model ? null : next
      setModel(next)
      setSource(starts.source ?? (starts.model ? APP_SOURCE : null))
      setEffort(starts.effort)
      setPermission(starts.harness ? starts.permission : startingPermission(currentHarness))
      setFast(starts.fast && currentHarness.fast_supported === true)
      if (targetProjects.some(({ id }) => id === waiting.projectId)) setProjectId(waiting.projectId)
    }
    return () => {
      cancelled = true
      stopModels()
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [currentHarness?.id, connection.state, target, setupSeed?.nonce, waitingForAccount, accountCatalogKey])
  useEffect(() => {
    if (paired || connection.state !== 'connected') return
    // A failure is not said here: the App's own models still start a chat, and
    // the Models tab shows what went wrong.
    connectionsFor?.(target)?.catch(() => {})
  }, [paired, connection.state, target, connectionsFor])
  // An App whose default is a connection starts there, visibly: its model and
  // source are in the picker before the first message, not decided after it.
  // Its models can still be on their way, and then its first one follows.
  useEffect(() => {
    if (!appDefault || asksForAccount || pendingPreset.current) return
    if (source !== null && (source !== appDefault.source || model || !appDefault.model)) return
    setSource(appDefault.source)
    pinnedModel.current = null
    setModel(appDefault.model)
    setEffort(null)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [source, appDefault?.source, appDefault?.model, asksForAccount, currentHarness?.id, nativeModelsPending])

  const chosenProject = targetProjects.find((p) => p.id === projectId && !folderless(p)) ?? null
  // The chat's workspace is the project's folder; no project, no
  // workspace - the chat runs in the home folder on its machine.
  const workspace = chosenProject?.folders[0] ?? null
  const unresolvedProject = !planSelected && Boolean(projectId) && !workspace
  // Whether the chosen folder is in a git repository, read from git's own
  // files on the machine the chat runs on.
  useEffect(() => {
    // Until this folder's answer arrives, the last folder's must not stand:
    // a quick send would ask for a worktree of a folder that is not in git.
    setInGit(false)
    if (!workspace || connection.state !== 'connected' || missingMachine || targetOffline) {
      return undefined
    }
    let cancelled = false
    const targetApi = apiFor(target)
    Promise.resolve(targetApi?.gitPlaces ? targetApi.gitPlaces([workspace]) : null)
      .then((answer) => { if (!cancelled) setInGit(Boolean(answer?.places?.[workspace])) })
      .catch(() => { if (!cancelled) setInGit(false) })
    return () => { cancelled = true }
  }, [apiFor, target, workspace, connection.state, missingMachine, targetOffline])
  const startInWorktree = !planSelected && worktree && inGit && Boolean(workspace) && !botTarget
  const projectUnavailable = Boolean(projectRead?.rows || projectsFailed)
  const projectLabel = unresolvedProject
    ? projectUnavailable ? 'Project unavailable' : 'Loading project…'
    : 'No project'
  const projectBlocked = projectUnavailable
    ? 'The selected project is unavailable. Choose a project or select No project.'
    : 'Waiting for the selected project. Choose No project to start without it.'
  const projectPickerNote = targetOffline ? 'This computer is offline.'
    : missingMachine ? 'Choose a computer to see its projects.'
    : connection.state !== 'connected' ? 'Not connected.'
    : projectsFailed ? (projectRead?.rows ? 'Showing the last project list. Reconnecting…' : 'Couldn’t load projects. Retrying…')
    : !projectRead ? 'Loading projects…' : null

  // The composer's own bound, from the same rule the answer's 413 is explained
  // by: null while the message fits, the sentence when it does not. It counts
  // the body (the escaped text plus the request's reserve), so a newline-heavy
  // message is stopped here rather than by the daemon.
  // What rides the first message besides its words: pictures, and elements
  // picked in the browser - kept under 'new' until the chat exists
  // (attachments.js). Whether the app reads pictures is the daemon's
  // honors.attachments for the machine the chat will run on.
  const attached = useAttachments(composerKey)
  const takesImages = takesPictures(currentHarness, currentHarness?.id)
  const bound = outgoing(text, attached, { images: takesImages, app: harnessLabel(currentHarness) ?? 'This App', remote: Boolean(target) && target !== thisDevice }).error
  const canSend =
    (text.trim().length > 0 || attached.length > 0) && !busy && currentHarness && connection.state === 'connected'
    && !accountsBlocked && !planModelsBlocked && !targetOffline && !missingMachine && !unresolvedProject && !bound
  // A disabled send says why, the way the rule composer's does; the enabled one
  // names the key.
  const sendWhy = !currentHarness
    ? 'Pick an App first.'
    : connection.state !== 'connected'
      ? 'Not connected.'
      : accountsBlocked
        ? accountLost || (chosenAccount.blocked && !accountState.loading && !accountState.error)
          ? 'Choose an App account first.' : 'Check the App account first.'
      : planModelsBlocked
        ? modelsPending ? 'Wait for models available to this ChatGPT plan.' : 'No models are available with this ChatGPT plan.'
        : targetOffline
          ? 'That machine is offline.'
          : missingMachine
            ? 'Choose a computer to run this chat.'
            : unresolvedProject
              ? projectBlocked
              : bound
                ? bound
                : text.trim().length === 0 && attached.length === 0
                  ? 'Describe the task first.'
                  : null
  // The harness's own pre-send facts, each in its own words: what its
  // config says a fresh chat runs (grok's config.toml, agy's settings,
  // claude's priority chain), then its catalog's default marker (codex's
  // isDefault, claude's `default` alias - the row its own picker marks
  // recommended). Neither, and the slot stays reserved.
  // All of it is the existing sign-in's, so an account goes without.
  const configDefault = managedAccountId ? null : currentHarness?.default_model ?? null
  const catalogDefault = borrowedModels ? null : models.find((m) => m.is_default)?.model ?? null
  const resolvedDefault = configDefault ?? catalogDefault
  // The pre-send fact's label, in the harness's own words: the config's
  // model name where the catalog knows it, the id where it doesn't.
  const resolvedDefaultName = resolvedDefault
    ? modelDisplayName(models, resolvedDefault, currentHarness?.id)
    : null
  const defaultLabel =
    resolvedDefaultName && !managedAccountId && currentHarness?.default_effort
      ? `${resolvedDefaultName} · ${currentHarness.default_effort}`
      : resolvedDefaultName
  // What is in flight here, from the one vocabulary (status-words.js): the three
  // statuses a chat is busy in, whether the row comes from the daemon or from the
  // console's own word for them.
  // The effort slot follows the model slot's rule: only where the active
  // model advertises tiers. An effort the active model doesn't offer is
  // dropped, not rendered - never a dead selection.
  const activeModel = model && !sourceId ? models.find((m) => m.model === model) : null
  const effortTiers = activeModel?.reasoning_efforts ?? []
  const [effort, setEffort] = useState(opening.effort)
  const chosenEffort = effortTiers.includes(effort) ? effort : null
  // The permission slot: only where the harness has its own words (claude,
  // codex, grok). The picker offers the harness's vocabulary; the
  // harness's own default row is marked. Unset sends nothing - the
  // harness's default holds. A word that the harness no longer offers is
  // dropped, like the effort slot's.
  const permissionWords = planSelected ? [] : currentHarness?.permission_modes ?? []
  const permissionTitle = permissionWords.some((word) => word?.native) ? 'Mode' : 'Permission'
  const permissionItems = permissionModeItems(permissionWords)
  const defaultPermission = resolvePermissionWord(permissionWords, currentHarness?.default_permission)
  const [permission, setPermission] = useState(opening.permission)
  const pickPermission = (id) => {
    chosenByHand()
    // The person's own pick is where the next new chat starts too.
    rememberPermission(currentHarness.id, id, permissionWords)
    setPermission(id)
  }
  const chosenPermission = resolvePermissionWord(permissionWords, permission)
  const chosenPermissionLabel = permissionModeLabel(
    permissionWords,
    chosenPermission,
    currentHarness?.default_permission,
  )

  // ---- the draft's choices ----
  // Kept beside its text for as long as there is something to send. A model
  // the App's list chose is left out, so it still follows that list later.
  useEffect(() => {
    // The starred setup's own project goes with its star.
    placeRef.current = { target, projectId: projectId === opening.pending?.projectId ? null : projectId, workspace: null }
    keptPlaces.keep(composerKey, placeRef.current)
    // A setup still waiting for its App's lists is a choice already.
    const waiting = pendingPreset.current?.harness === harness ? pendingPreset.current : null
    const picked = {
      model: (model === pinnedModel.current ? null : model) ?? waiting?.model ?? null,
      effort: effort ?? waiting?.effort ?? null,
      permission: permission ?? waiting?.permission ?? null,
    }
    const chosen = !waiting && Boolean(picked.model || picked.effort || picked.permission)
    draftChoices.write(composerKey, text === '' && !attached.length ? null : {
      target, projectId, ...picked,
      harness: draftApp({ wanted: harness, shown: currentHarness?.id ?? null, chosen }),
      source: source ?? waiting?.source ?? null,
      fast: fast || waiting?.fast === true,
      account: askedAccount,
      accountPick: accountSelection,
      bot: botTarget,
    })
  }, [composerKey, placeRef, text === '', attached.length, target, projectId, harness, currentHarness?.id, model, source,
    effort, permission, fast, askedAccount, accountSelection, botTarget])
  useEffect(() => {
    keptPlaces.keep(composerKey, placeRef.current)
    return () => keptPlaces.drop(composerKey)
  }, [composerKey, placeRef])

  // ---- presets ----
  // A preset records another moment, so it names its own harness, model and
  // project rather than the ones on screen: the labels it speaks in have to
  // come from its own fields, not from the current selection.
  const presetLabels = (preset) => {
    const row = preset.projectId ? targetProjects.find((p) => p.id === preset.projectId) ?? null : null
    return {
      harnessLabel: harnessLabel(preset.harness, harnessList),
      modelLabel: preset.model ? prettyModelName(preset.model, preset.harness) : null,
      effortLabel: preset.effort,
      permissionLabel: preset.permission ? permissionModeLabel(null, preset.permission) : null,
      projectLabel: row ? projectName(row) : null,
      currentHarnessLabel: currentHarness ? harnessLabel(currentHarness) : null,
    }
  }
  const chipLabel = (preset) => {
    if (preset.name) return preset.name
    const labels = presetLabels(preset)
    return suggestedPresetName({
      modelLabel: labels.modelLabel,
      harnessLabel: labels.harnessLabel,
      effort: preset.effort,
      projectLabel: labels.projectLabel,
    })
  }
  // What the Save chip would name this setup right now: what it is, in the
  // words the pickers above show ("Opus high, this repo").
  const suggestedForNow = () => {
    const row = targetProjects.find((p) => p.id === projectId) ?? null
    return suggestedPresetName({
      modelLabel: model ? (shownModelName ?? prettyModelName(model, currentHarness?.id)) : null,
      harnessLabel: currentHarness ? harnessLabel(currentHarness) : null,
      effort: chosenEffort,
      projectLabel: row ? projectName(row) : null,
    })
  }
  const applyPreset = (preset) => {
    if (!preset) return
    const fastIds = available.filter((h) => h.fast_supported === true).map((h) => h.id)
    const harnessThere = available.some((h) => h.id === preset.harness)
    // A setup that names no account keeps the one on screen.
    const asked = setupAccount(preset)
    if (asked) setAskedAccount(asked)
    if (!harnessThere) {
      // The harness is gone, so its model, effort and approval word have
      // nothing to attach to. The project still travels, and the note says
      // what stayed behind - never a silent partial apply.
      const { slots, notes } = settlePreset(preset, {
        harnesses: available.map((h) => h.id),
        fastSupported: fastIds,
        models: [],
        permissions: [],
        projects: targetProjects.map((p) => p.id),
        labels: presetLabels(preset),
      })
      if (slots.projectId) setProjectId(slots.projectId)
      if (asked && connectionOf(sourceRef.current)) {
        pinnedModel.current = null
        setModel(null)
        setSource(null)
      }
      return
    }
    const asksHere = setupAccountFits(asked, { harness: preset.harness, target, thisDevice })
    if (currentHarness && preset.harness !== currentHarness.id) {
      // A harness switch resets every slot below this line, so the preset
      // waits for the new harness's model list and settles in that effect.
      pendingPreset.current = preset
      setHarness(preset.harness)
      return
    }
    if (asksHere && asked.id !== managedAccountId
      && (accountState.loading || accountState.accounts.some(({ id, status }) => id === asked.id && status === 'ready'))) {
      // Another account has another list, and the setup settles on that one.
      pendingPreset.current = preset
      return
    }
    const { slots, notes } = settlePreset(preset, {
      harnesses: available.map((h) => h.id),
      fastSupported: fastIds,
      models,
      permissions: permissionWords,
      projects: targetProjects.map((p) => p.id),
      labels: presetLabels(preset),
    })
    pinnedModel.current = null
    setModel(slots.model)
    setSource(slots.model ? APP_SOURCE : null)
    setEffort(slots.effort)
    setPermission(slots.permission)
    setFast(slots.fast && currentHarness?.fast_supported === true)
    if (slots.projectId) setProjectId(slots.projectId)
  }
  // Naming a preset is one step, in place: the Save chip becomes an input
  // prefilled with what the setup is, and Enter keeps it. The ref holds the
  // editing value so Enter and the blur it causes cannot both commit and
  // save the same setup twice.
  const presetEditingRef = useRef(null)
  presetEditingRef.current = presetEditing
  const beginSave = () => {
    setPresetMenu(null)
    setPresetEditing({ id: 'new', draft: suggestedForNow() })
  }
  const beginRename = (preset) => {
    setPresetEditing({ id: preset.id, draft: chipLabel(preset) })
  }
  const commitPresetName = () => {
    const editing = presetEditingRef.current
    if (!editing) return
    presetEditingRef.current = null
    setPresetEditing(null)
    const draft = editing.draft.trim().slice(0, NAME_LIMIT)
    if (!draft) return
    if (editing.id === 'new') {
      const preset = presetFromState({
        name: draft,
        harness: currentHarness?.id,
        model,
        effort: chosenEffort,
        permission: chosenPermission,
        projectId,
        fast,
        appAccountId: onThisComputer ? managedAccountId : null,
      })
      if (!preset) return
      if (managedAccountId && !onThisComputer) setCarryNote(ACCOUNT_NOT_SAVED)
      setPresets(storePresets([...presets, preset]))
      return
    }
    const row = presets.find((p) => p.id === editing.id)
    if (!row) return
    setPresets(storePresets(replacePreset(presets, { ...row, name: draft })))
  }
  const cancelPresetName = () => {
    presetEditingRef.current = null
    setPresetEditing(null)
  }
  const deletePreset = (id) => {
    setPresetMenu(null)
    setPresets(storePresets(removePreset(presets, id)))
  }
  const toggleDefaultPreset = (id) => {
    setPresetMenu(null)
    if (id === starred) startWithLast()
    else startWithSetup(id)
  }
  const presetKeyDown = (e) => {
    if (e.key === 'Enter') {
      e.preventDefault()
      e.stopPropagation()
      commitPresetName()
    } else if (e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      cancelPresetName()
    }
  }
  const presetNameInput = (editing) => (
    <input
      className="nc-preset nc-preset-input"
      value={editing.draft}
      onChange={(e) => setPresetEditing({ id: editing.id, draft: e.target.value })}
      onKeyDown={presetKeyDown}
      onBlur={commitPresetName}
      aria-label="Name this setup"
      maxLength={NAME_LIMIT}
      spellCheck={false}
      autoComplete="off"
      autoFocus
    />
  )
  // The model the chat runs from its first breath: the user's pick, else
  // the catalog's default where the harness's config names none. The
  // daemon resolves the config case itself at create (pairing grok's
  // default effort with it); a catalog-only default - claude's `default`
  // alias - would otherwise stay unnamed until the first turn's init
  // frame reports it.
  const startModel = model ?? (sourceId || configDefault ? null : catalogDefault)

  // The App is chosen, so it starts now and not at Send. `startChat` sends the
  // same words, or the daemon would start another.
  const earlyStart = currentHarness ? earlySource({
    accountId: managedAccountId,
    source,
    connections: machineModels?.connections,
    start: (known) => chatStart({
      app: currentHarness.id, source,
      connections: takesConnections(currentHarness.id, known) ? known : null,
    }),
  }) : null
  useEarlyChat(apiFor(null), earlyChat({
    ready: focused && !paired && !busy && connection.state === 'connected' && !accountsBlocked
      && !needsSignIn && !unresolvedProject,
    here: onThisComputer,
    pending: modelsPending,
    worktree: startInWorktree,
    bot: botTarget,
    plan: planSelected,
    app: currentHarness?.id,
    workspace,
    model: earlyStart?.model !== undefined ? earlyStart.model : managedAccountId ? model : startModel,
    fast,
    effort: chosenEffort,
    permissionMode: chosenPermission,
    start: earlyStart,
    accountId: managedAccountId,
    target,
    synced: cloudMode,
  }), text)

  const appModelItems = [
    ...((currentHarness?.id === 'kilo' || borrowedModels) && models.length > 0 ? [{ id: '', name: 'App default' }] : []),
    ...models.map((m) => ({
      id: m.model,
      name: prettyModelName(m.display_name ?? m.model, currentHarness?.id),
      resolved_model: m.resolved_model,
      // The harness's own two extra facts, where its catalog carries them:
      // the second line (a cost tier) and the hover sentence. Shown as sent;
      // the console never invents either.
      detail: m.detail ?? null,
      note: m.note ?? null,
    })),
  ]
  const { items: modelItems } = modelSections({
    app: currentHarness?.id, appName: harnessLabel(currentHarness), appModels: appModelItems, connections, sharing,
    selected: { model, source },
  })
  // A server is connected on the computer that will run it.
  const connectHere = !web && (!target || target === thisDevice)
  const canPickModel = appModelItems.length > 0 || Boolean(connections)
  const hasModel = canPickModel || Boolean(resolvedDefault)
  // A captured catalog carries the moment it was captured (a harness that
  // ships its list with RMA has no capture and so no age to show).
  const catalogCapturedAt = managedAccountId ? null : currentHarness?.models_captured_at ?? null
  // Capture this harness's catalog again from the model menu's footer. Only
  // this machine can: the daemon runs the harness's own CLI. The list is
  // replaced in place; a refusal (a chat is running) or a failed capture is
  // the daemon's sentence, shown in the footer where the age was.
  const refreshCatalog = async () => {
    if (!currentHarness || catalogRefreshing) return
    setCatalogRefreshing(true)
    setCatalogError(null)
    try {
      const list = (await refreshModels(currentHarness.id, target)) ?? []
      setModels(list)
      setModelsPending(false)
    } catch (err) {
      // The daemon's own sentence, quoted as its words: a chat is running on
      // the harness, or the capture failed.
      setCatalogError(errorCopy(err))
    } finally {
      setCatalogRefreshing(false)
    }
  }
  const shownModelName = model
    ? sourceId ? connectedModelName(connections, sourceId, model) : modelDisplayName(models, model, currentHarness?.id)
    : sourceId ? connections.find((entry) => entry.id === sourceId)?.name ?? null : defaultLabel
  const chosenSource = sourceId ? connections.find((entry) => entry.id === sourceId) ?? null : null
  const sourceName = chosenSource?.name ?? null
  // The machine tries the source the person chose, or made the default, even
  // when its last test failed. So it is said here, before the first message.
  const sourceTrouble = sourceId
    ? sourceProblem({ app: currentHarness?.id, appName: harnessLabel(currentHarness), connection: chosenSource, sharing })
    : null
  const pickModel = ({ model: next, source: from }) => {
    chosenByHand()
    // A connected model runs on no account, so that is a choice too.
    if (accountLost && connectionOf(from)) setAskedAccount(null)
    pinnedModel.current = null
    setModel(next || null)
    setSource(from)
    setEffort(null)
    closeModel()
  }
  const offer = paired || !currentHarness ? null : startOffer({
    app: currentHarness.id, appName: harnessLabel(currentHarness), source, connections, sharing,
  })
  const startsHere = Boolean(!paired && sourceId && appDefault?.source === sourceId)
  const [startSaving, setStartSaving] = useState(false)
  const [startError, setStartError] = useState(null)
  const startThere = async () => {
    if (startSaving) return
    setStartSaving(true)
    setStartError(null)
    try {
      await apiFor(target).updateConnection(offer.connection ?? offer.from, {
        apps: { [currentHarness.id]: { is_default: Boolean(offer.connection) } },
      })
      // The machine clears the earlier default, which is another connection.
      await refreshConnections(target)
    } catch (err) {
      setStartError(errorCopy(err))
    } finally {
      setStartSaving(false)
    }
  }
  // What was just added is what this chat runs on, in an App that can take it.
  const takeAdded = (added) => {
    setAddingModels(false)
    if (voiceOnly(added)) return
    const options = { apps: available.map((entry) => ({ id: entry.id, name: harnessLabel(entry), installed: true })), chatgptSharing: sharing }
    const plan = isChatGpt(added)
    const problemIn = (entry) => sourceProblem({ app: entry.id, appName: harnessLabel(entry), connection: added, sharing })
    // A plan's models are still on their way, but where it works is known. One
    // added in spite of a failed test is still what the person asked for.
    const works = plan ? ['codex'] : openingModel(added) ? available.filter((entry) => !problemIn(entry)).map((entry) => entry.id) : []
    const pick = { model: openingModel(added), source: added.id }
    if (works.includes(currentHarness.id)) pickModel(pick)
    else {
      const app = plan ? 'codex' : startingApp(added, options) ?? works[0]
      if (!available.some((entry) => entry.id === app)) {
        setStartError(plan ? 'Install Codex to use your ChatGPT plan.' : openingModel(added) ? `${added.name} was added, but this chat can't use it. ${problemIn(currentHarness)}` : `${added.name} has no chat models.`)
        return
      }
      pendingPreset.current = { harness: app, ...pick }
      if (accountLost) setAskedAccount(null)
      setHarness(app)
    }
  }

  const openPicker = (kind) => (e) => {
    const opener = composerOpener(boxRef.current, kind, e?.currentTarget)
    if (!opener) return false
    cancelExit()
    setPicker({ kind, opener })
    return true
  }
  const leavePermission = () => dismiss('permission')
  const leaveEffort = () => dismiss('effort')
  const closeModel = () => dismiss('model')
  const leaveHarness = (intent) => dismiss('harness', intent === 'manage' ? () => setManagingHarnesses(true)
    : intent === 'accounts' ? openAccounts : null)

  const togglePicker = (kind) => (event) => {
    if (picker?.kind !== kind) return openPicker(kind)(event)
    if (kind === 'project') setPicker(null)
    else dismiss(kind)
    return true
  }
  const openPermissionPicker = togglePicker('permission')
  const toggleProject = togglePicker('project')
  const toggleEffort = togglePicker('effort')
  const openModelPicker = (event) => {
    // A server can have gone since the last look; the list on hand shows
    // meanwhile.
    if (connections && picker?.kind !== 'model') refreshConnections(target).catch(() => {})
    return togglePicker('model')(event)
  }

  // The keyboard acts on the focused pane's composer (keyboard.jsx); a
  // picker that isn't on screen (no catalog, no permission words) lets
  // its key fall through.
  const boxRef = useRef(null)
  const inputRef = useRef(null)
  useLayoutEffect(() => {
    // Options expand above a fixed toolbar. Ease the affected content from
    // its current visual position, including when the user reverses mid-move.
    for (const { node, top } of optionsAnchors.current) {
      if (!node.isConnected) continue
      node.getAnimations().find(animation => animation.id === 'phone-options')?.cancel()
      const shift = top - node.getBoundingClientRect().top
      if (Math.abs(shift) >= 1) {
        node.animate([{ translate: `0 ${shift}px` }, { translate: '0 0' }], {
          id: 'phone-options', duration: 180, easing: 'cubic-bezier(0.2, 0.65, 0.3, 1)',
        })
      }
    }
    optionsAnchors.current = []
  }, [optionsOpen])
  const bootDraftApplied = useRef(false)
  const pendingBootCaret = useRef(null)
  useLayoutEffect(() => {
    if (!bootDraft || bootDraftApplied.current) return
    bootDraftApplied.current = true
    bootDraft.clear()
    if (bootDraft.focused) pendingBootCaret.current = bootDraft
    if (bootDraft.text !== null) setText(bootDraft.text)
  }, [bootDraft, setText])
  useLayoutEffect(() => {
    const caret = pendingBootCaret.current
    const field = inputRef.current
    if (!caret || !field || (caret.text !== null && field.value !== caret.text)) return
    pendingBootCaret.current = null
    field.focus({ preventScroll: true })
    field.setSelectionRange(caret.start, caret.end)
  }, [bootDraft, text])
  useEffect(() => {
    if (!phone || !inputRef.current) return
    const field = inputRef.current
    const fit = () => {
      field.style.height = 'auto'
      field.style.height = `${Math.min(field.scrollHeight, 144)}px`
    }
    fit()
    window.addEventListener('resize', fit)
    return () => window.removeEventListener('resize', fit)
  }, [text])
  // The / and @ menus for the chat this screen will start: its harness,
  // its folder, the machine it will run on.
  const cloudReady = signedIn(cloud)
  const menus = useComposerMenus({
    text,
    setText,
    inputRef,
    harness: currentHarness?.id,
    workspace,
    deviceId: target,
    inChat: false,
    cloudReady,
    choicesFor: (arg) => {
      if (arg === 'model') return modelChoices(modelItems)
      if (arg === 'effort') return effortTiers.map((e) => ({ id: e }))
      if (arg === 'fast') return [{ id: 'on' }, { id: 'off' }]
      if (arg === 'permission') return permissionWords.map((w) => ({ id: w.w, name: w.l }))
      return []
    },
    // The same pickers and values as the controls under the message.
    panel: {
      attach: () => attachInput.pickFile(),
      model: canPickModel ? { value: shownModelName ?? 'Default model', open: () => fromPanel(openModelPicker) } : null,
      effort: model && effortTiers.length ? { tiers: effortTiers, value: chosenEffort, set: setEffort } : null,
      fast: !planSelected && currentHarness?.fast_supported === true ? { on: fast, set: () => toggleFast() } : null,
      permission: permissionItems.length ? { value: chosenPermissionLabel, open: () => fromPanel(openPermissionPicker) } : null,
    },
  })
  // On a phone these controls wait behind Chat options, and a picker opens
  // from its control.
  const fromPanel = (open) => {
    if (open()) return
    showPhoneOptions(true)
    requestAnimationFrame(() => open())
  }
  // The browser pane's "attach to the chat" lands here: appended to the
  // draft, then the focus comes back so the user keeps writing. Claimed
  // again on focus, so the focused composer wins when panes split.
  const attach = (snippet) => {
    setText((t) => (t ? `${t}\n\n${snippet}` : snippet))
    requestAnimationFrame(() => inputRef.current?.focus())
  }
  // The claim belongs to this composer: it is released when the screen goes
  // away, so the browser pane says "no chat open" instead of attaching to a
  // composer that no longer exists. A focus takes the bus again (a split
  // pane's other composer may hold it), so the claim held here goes first.
  const releaseInserter = useRef(null)
  // The same moment names this the focused composer for attachments.js, so
  // the browser's text (claimInserter) and its pictures (addAttachment)
  // land in the one composer the user is in.
  const releasePictures = useRef(null)
  const takeInserter = () => {
    releaseInserter.current?.()
    releaseInserter.current = claimInserter(attach, composerKey, inputRef)
    releasePictures.current?.()
    releasePictures.current = setFocusedComposer(composerKey)
  }
  // Paste, drop and the attach button; off where the app reads no pictures.
  const attachInput = useAttachInput(composerKey, {
    enabled: takesImages,
    onError: setError,
    refuse: currentHarness && !takesImages ? takesNoPictures(harnessLabel(currentHarness)) : null,
    disabled: busy || !currentHarness || connection.state !== 'connected' || targetOffline,
    inputRef, setText, workspace,
    projectId: chosenProject?.id ?? null, deviceId: target || thisDevice,
    onReference: () => menus.begin('@'),
    onCommands: () => menus.begin('/'),
    onPlugins: onOpenPlugins,
  })
  useEffect(() => {
    releaseInserter.current = claimInserter(attach, composerKey, inputRef, focused)
    if (focused) releasePictures.current = setFocusedComposer(composerKey)
    return () => {
      releaseInserter.current?.()
      releaseInserter.current = null
      releasePictures.current?.()
      releasePictures.current = null
    }
  }, [focused, composerKey])
  const toggleFast = () => {
    chosenByHand()
    setFast((v) => !v)
  }
  const chooseModel = (id) => {
    pinnedModel.current = null
    setModel(id)
    setSource(APP_SOURCE)
    setEffort(null)
  }
  useShortcut(
    'focus-composer',
    () => {
      if (!inputRef.current) return false
      inputRef.current.focus()
    },
    focused,
  )
  // Steer with nothing running is an ordinary send: Ctrl+Enter starts the chat.
  useShortcut(
    'steer',
    () => {
      if (!canSend) return false
      start()
    },
    focused,
  )
  useShortcut('pick-model', () => canPickModel ? openModelPicker() : false, focused)
  useShortcut('pick-effort', () => model && effortTiers.length ? toggleEffort() : false, focused)
  useShortcut('pick-permission', () => permissionItems.length ? openPermissionPicker() : false, focused)
  useShortcut('pick-harness', () => togglePicker('harness')(), focused)
  useShortcut(
    'toggle-fast',
    () => {
      if (!currentHarness?.fast_supported) return false
      toggleFast()
    },
    focused,
  )
  useModelSwitches((i) => {
    if (!models[i]) return false
    chooseModel(models[i].model)
  }, focused)
  usePaletteSource(
    'model',
    () =>
      models.length
        ? {
            title: 'Switch model',
            items: models.map((m) => ({
              id: m.model,
              name: prettyModelName(m.display_name ?? m.model, currentHarness?.id),
              icon: <ModelMark maker={modelMaker(currentHarness?.id, m.model, m.resolved_model)} size={14} />,
            })),
            selectedId: sourceId ? null : model,
            choose: chooseModel,
          }
        : null,
    focused,
  )
  usePaletteSource(
    'effort',
    () =>
      effortTiers.length
        ? {
            title: 'Set effort',
            items: effortTiers.map((t) => ({ id: t, name: t })),
            selectedId: chosenEffort,
            choose: setEffort,
          }
        : null,
    focused,
  )
  usePaletteSource(
    'permission',
    () =>
      permissionItems.length
        ? {
            title: 'Set permission',
            items: permissionItems,
            selectedId: chosenPermission ?? defaultPermission,
            choose: pickPermission,
          }
        : null,
    focused,
  )
  const hintModel = useHint('pick-model')
  const hintEffort = useHint('pick-effort')
  const hintHarness = useHint('pick-harness')
  const hintPermission = useHint('pick-permission')
  const hintFast = useHint('toggle-fast')

  const start = async () => {
    if (!canSend) return
    const clearSentDraft = captureDraft()
    advanceComposerDraft(composerKey)
    setBusy(true)
    setError(null)
    try {
      // RMA's commands set this chat's start (model, effort, fast,
      // permissions), its name, and whether it goes on Cloud; the rest is
      // the first message.
      // A command the App can only run in its terminal is refused, with the
      // reason, before a chat is made for it.
      const refused = refusalFor(text.trim(), menus.commands, { app: harnessLabel(currentHarness), listed: menus.listed })
      if (refused) throw new Error(refused)
      // The App's own words for what this screen sets (/models, /thinking)
      // count as RMA's; the ones that need a chat wait for one.
      const before = ['model', 'effort', 'fast', 'permissions', 'rename', 'help', ...Object.keys(ACTION_TARGETS)]
      const { run, text: message } = takeCommands(text.trim(), [
        ...ownCommands({ inChat: false, cloud: cloudReady }),
        ...menus.appCommands.filter((c) => before.includes(c.action)),
      ])
      const picked = Object.fromEntries(run.map((c) => [c.action ?? c.name, c.arg]))
      // `/model My server/qwen` names a source with its model. A word nobody
      // knows stays with the source on screen.
      const typed = picked.model ? typedModel({
        items: modelItems, connections, source, word: picked.model,
        app: currentHarness.id, appName: harnessLabel(currentHarness), sharing,
      }) : null
      if (typed?.problem) throw consoleError(typed.problem)
      if (typed) picked.model = typed.model
      if (planSelected && connectionOf(typed?.source)) {
        // The plan's rules shaped this screen (no folder, no pictures), so the
        // source moves first and the message waits for a second look.
        setModel(typed.model)
        setSource(typed.source)
        throw consoleError('This chat now uses your own model instead of your ChatGPT plan. Remove the /model command and send again.')
      }
      const startSource = typed ? typed.source : source
      if ('help' in picked) setShowHelp(true)
      for (const action of Object.keys(ACTION_TARGETS)) {
        if (!(action in picked)) continue
        const target = ACTION_TARGETS[action]
        if (target.view) requestApp('view', { id: target.view })
        else openPopup('settings', { section: target.settings })
      }
      if (picked.permissions) rememberPermission(currentHarness.id, picked.permissions, permissionWords)
      const fastPicked = !planSelected && ('fast' in picked ? (picked.fast ? picked.fast.toLowerCase() === 'on' : !fast) : fast)
      // The first message's pictures and picked elements, refused here when
      // the app can't take them - before a chat is made.
      const sent = attached
      const payload = outgoingOrThrow(message, sent, {
        images: takesImages,
        app: harnessLabel(currentHarness),
        remote: Boolean(target) && target !== thisDevice,
      })
      if (!payload.text && !payload.attachments.length) {
        // Only commands: they set this screen's pickers.
        if (typed) {
          setModel(typed.model)
          setSource(typed.source)
        }
        if (picked.effort) setEffort(picked.effort)
        if ('fast' in picked) setFast(fastPicked)
        if (picked.permissions) setPermission(picked.permissions)
        clearSentDraft()
        return
      }
      // Optional Home @Bot routing: when sending without an explicit Bot target
      // on a prompt mentioning `@handle` or untargeted Bot intent, resolve
      // gracefully via POST /sessions/route while preserving the App-direct flow.
      let resolvedBotId = !paired && !planSelected ? botTarget?.id ?? null : null
      let resolvedParticipants = !paired && !planSelected && Array.isArray(botTarget?.participantBotIds) && botTarget.participantBotIds.length
        ? botTarget.participantBotIds
        : null
      if (!paired && !planSelected && !resolvedBotId && payload.text) {
        const hasBotMention = /(?:^|\s)@[a-z0-9][a-z0-9_-]{0,47}\b/i.test(payload.text)
        const hasBotIntent = /\b(?:ask|tell|have)\s+(?:my\s+)?bot\b/i.test(payload.text)
        if (hasBotMention || hasBotIntent) {
          try {
            const targetApi = apiFor(target)
            if (targetApi?.ready && typeof targetApi.call === 'function') {
              const routed = await targetApi.call(
                'POST',
                '/sessions/route',
                { prompt: payload.text },
                { timeoutMs: 2500 },
              )
              if (routed?.bot_id) {
                resolvedBotId = routed.bot_id
                if (Array.isArray(routed.participant_bot_ids) && routed.participant_bot_ids.length) {
                  resolvedParticipants = routed.participant_bot_ids
                }
              }
            }
          } catch {
            /* graceful fallback to App-direct chat when route is unavailable */
          }
        }
      }
      // Where the chat starts is said in as many words. The machine's list may
      // still be on its way, and without it the machine would decide alone.
      let start = { source: connectionOf(startSource) ?? undefined }
      if (!paired && !managedAccountId) {
        let known = machineModels?.connections ?? null
        let older = machineModels?.error?.code === NEEDS_NEWER_RMA
        if (!known && !older) {
          try {
            known = await connectionsFor(target)
          } catch (err) {
            older = err?.code === NEEDS_NEWER_RMA
          }
        }
        start = chatStart({
          app: currentHarness.id, source: startSource, older,
          connections: takesConnections(currentHarness.id, known) ? known : null,
        })
      }
      const startEndpoint = start.source
      const requestedModel = picked.model ?? (start.model !== undefined ? start.model : managedAccountId ? model : startModel)
      if (planSelected && picked.model && !models.some((row) => row.model === picked.model)) {
        throw new Error('That model isn’t available with this ChatGPT plan.')
      }
      const selectedModel = planSelected
        ? selectCatalogModel(models, requestedModel, { fallbackToFirst: true })
        : requestedModel
      const pointed = mentionedChats(message, chats)
      // A Bot has its own setup, so a chat with one says nothing about the next.
      const used = resolvedBotId ? null : {
        harness: currentHarness.id,
        // A model nobody picked stays the App's to choose.
        model: connectionOf(startEndpoint) || picked.model || model !== pinnedModel.current ? selectedModel : null,
        source: connectionOf(startEndpoint),
        effort: picked.effort ?? chosenEffort,
      }
      const setup = [
        planSelected ? null : workspace,
        currentHarness.id,
        selectedModel ?? undefined,
        fastPicked || undefined,
        picked.effort ?? chosenEffort ?? undefined,
        planSelected ? undefined : picked.permissions ?? chosenPermission ?? undefined,
      ]
      const place = {
        deviceId: planSelected ? null : target,
        synced: !planSelected && (cloudMode || 'sync' in picked || 'cloud' in picked),
        // Said in as many words, so an App whose default is a connection does
        // not take over a chat the person put on the App's own models. An
        // App account already says it.
        endpointId: startEndpoint,
        appAccountId: connectionOf(startEndpoint) ? null : managedAccountId,
        botId: resolvedBotId,
        ...(resolvedParticipants ? { participantBotIds: resolvedParticipants } : {}),
        ...(startInWorktree && !resolvedBotId && !resolvedParticipants ? { worktree: true } : {}),
      }
      const created = await sendOnce(composerKey, [setup, place], 'create', (_way, requestId) =>
        createChat(payload.text, ...setup, {
          ...place,
          mentionedChats: pointed,
          attachments: payload.attachments,
          returnDelivery: true,
          requestId,
        }))
      const id = typeof created === 'string' ? created : created.id
      if (used) rememberLast(used)
      if (providerAccounts && chosenAccount.selected) {
        rememberAppAccount(accountKey, chosenAccount.selected.id)
      }
      created.delivery?.catch((err) => {
        const chatKey = scopedComposerKey(id, composerScope)
        noteUnanswered(chatKey, [payload.text.trim(), pointed, payload.attachments], 'prompt', err)
        recoverDraft(chatKey, message, sent)
      })
      // A page or element shared from the browser before the chat existed.
      chatMade(id, tellDaemon, composerKey)
      // What was sent leaves; anything added meanwhile follows the message
      // into its chat's composer.
      for (const item of sent) removeAttachment(composerKey, item.id)
      moveAttachments(composerKey, scopedComposerKey(id, composerScope))
      // The chat is there: a name that failed must not send the message again.
      if (picked.rename) await renameChat(id, picked.rename).catch(() => {})
      rememberComposer(boxRef.current, id)
      clearSentDraft()
      draftChoices.sent(composerKey)
      onOpen(id)
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setBusy(false)
    }
  }

  // The one way a folder becomes a project: pick it on the machine that
  // will own it, and it registers there. The same dialog serves both
  // surfaces - a chat's project pick and the Add project button.
  const chooseProjectFolder = async (folder) => {
    pendingWorkspace.current = null
    setPicking(false)
    setAddProjectError(null)
    try {
      const project = await addProject([folder], { deviceId: target })
      setProjectId(project.id)
    } catch (err) {
      // The daemon's own words - a folder that is already a project, a
      // path that is not a folder - surface right beside the flow.
      setAddProjectError(errorCopy(err))
    }
  }

  // Switching machines: a project belongs to one machine, so the choice
  // starts over.
  const chooseTarget = (id) => {
    pendingWorkspace.current = null
    setTarget(id)
    setProjectId(null)
    setPicker(null)
  }

  // The saved setups, directly under the chatbox and above the destination
  // row: the chips and the Save chip belong with the App/model/effort pickers
  // they set, but stay outside the box so they do not crowd them. The chips
  // keep to one line and scroll sideways; Save setup stays fixed at the end.
  // Every control is a real button (or an input while naming), so the row is
  // Tab-reachable.
  const savePreset = (
    <>
      {presetEditing?.id === 'new' ? (
        presetNameInput(presetEditing)
      ) : (
        <button
          type="button"
          className="nc-preset nc-preset-save"
          onClick={beginSave}
          disabled={!currentHarness}
          title={currentHarness ? 'Save the current App, model, effort and permission as a setup' : 'Pick an App first.'}
        >
          <Plus size={12} weight="bold" aria-hidden="true" />
          Save this setup
        </button>
      )}
    </>
  )

  const presetsRow = (
    <div className="nc-presets-bar" role="group" aria-label="Saved setups">
      <div
        className="nc-presets"
        ref={presetsListRef}
        data-fade-left={presetFades.left || undefined}
        data-fade-right={presetFades.right || undefined}
      >
        {presets.map((preset) => {
          const menuOpen = presetMenu?.id === preset.id
          const isStarred = preset.id === starred
          const name = chipLabel(preset)
          return (
            <span className={`nc-preset-wrap${isStarred ? ' is-default' : ''}`} key={preset.id}>
              {presetEditing?.id === preset.id ? (
                presetNameInput(presetEditing)
              ) : (
                <button
                  type="button"
                  className={`nc-preset${isStarred ? ' on' : ''}`}
                  title={`${presetSummary(preset, presetLabels(preset))}.${isStarred ? ' New chats start with this.' : ''} Double-click to rename.`}
                  onClick={() => applyPreset(preset)}
                  onDoubleClick={() => beginRename(preset)}
                >
                  {/* A preset carries the name the person gave it (and, in
                      the summary form, the project it was saved in), so it
                      blurs with their other content. */}
                  {/* The mark says which harness the setup opens in, so a
                      row of presets reads as setups rather than as names. */}
                  <HarnessMark harness={preset.harness} size={12} />
                  <span className="pv">{name}</span>
                  {isStarred && (
                    <span className="nc-preset-default" title="New chats start with this">
                      <Star size={11} weight="fill" aria-hidden="true" />
                    </span>
                  )}
                </button>
              )}
              {presetEditing?.id !== preset.id && (
                <button
                  type="button"
                  className="nc-preset-menu"
                  aria-label={`Setup actions for ${name}`}
                  title="Setup actions"
                  aria-haspopup="menu"
                  aria-expanded={menuOpen}
                  onClick={(event) => setPresetMenu(menuOpen ? null : { id: preset.id, anchor: event.currentTarget })}
                >
                  <DotsThreeVertical size={16} weight="bold" aria-hidden="true" />
                </button>
              )}
              {menuOpen && (
                <ContextMenu
                  anchor={presetMenu.anchor}
                  anchorAlign="left"
                  label={`${name} setup actions`}
                  compact
                  onClose={() => setPresetMenu(null)}
                  items={[
                    {
                      label: isStarred ? 'Remove star' : 'Star, so new chats start with this',
                      icon: <Star size={14} weight={isStarred ? 'fill' : 'regular'} aria-hidden="true" />,
                      onSelect: () => toggleDefaultPreset(preset.id),
                    },
                    {
                      label: 'Rename setup',
                      icon: <PencilSimple size={14} aria-hidden="true" />,
                      onSelect: () => beginRename(preset),
                    },
                    { divider: true },
                    {
                      label: 'Delete setup',
                      icon: <TrashSimple size={14} aria-hidden="true" />,
                      danger: true,
                      onSelect: () => deletePreset(preset.id),
                    },
                  ]}
                />
              )}
            </span>
          )
        })}
        {savePreset}
      </div>
    </div>
  )

  const permissionPicker = (
    <>
      {permissionItems.length > 0 && (
        <button
          type="button"
          className="nc-meta nc-meta--picker"
          data-unset={!chosenPermission || undefined}
          onClick={openPermissionPicker}
          aria-haspopup="listbox"
          aria-expanded={picker?.kind === 'permission'}
          aria-label={`${permissionTitle}: ${chosenPermissionLabel}`}
          data-picker="permission"
          title={hintPermission(permissionTitle === 'Mode' ? 'Kilo Code mode' : 'What the app may do without asking')}
        >
          <span className="nc-mobile-field-label">{permissionTitle}</span>
          <span className="nc-picker-value">
            <PermissionIcon mode={chosenPermission ?? defaultPermission} />
            <span className="nc-control-label">{chosenPermissionLabel}</span>
            {phone && <CaretDown className="nc-picker-caret" size={13} aria-hidden="true" />}
          </span>
        </button>
      )}
      {(picker?.kind === 'permission' || permissionLeaving) && (
        <PickerMenu
          label={permissionTitle}
          portal
          wide
          align="right"
          place={phone ? 'above' : 'below'}
          hideSearch
          leaving={permissionLeaving}
          items={permissionItems}
          groups={null}
          selectedId={chosenPermission ?? defaultPermission ?? ''}
          onChoose={(id) => {
            pickPermission(id)
            leavePermission()
          }}
          onClose={leavePermission}
          opener={picker?.opener}
          renderIcon={permissionPickerIcon}
          renderSubline={(item) =>
            item.id === defaultPermission ? (
              <span className="nc-item-sub">
                {harnessLabel(currentHarness)} runs this by default
              </span>
            ) : null
          }
        />
      )}
    </>
  )

  const appName = currentHarness?.name ?? (mobileStatus?.kind === 'loading' ? 'Loading Apps…' : 'No App selected')
  // They come and go on their own, so they sit where they move nothing: under
  // the setups, or in the room over the greeting where the box is held to the bottom.
  const docked = phone || splitCompact
  const lateNotes = (
    <>
      {providerAccounts && accountState.loading && (
        <p className="nc-auth-note nc-accounts-wait" role="status">Checking App accounts…</p>
      )}
      {goneNote && <p className="nc-auth-note nc-accounts-wait nc-gone-note" role="status">{goneNote}</p>}
    </>
  )
  // What a folded box keeps behind Chat options.
  const foldedOptions = [
    ...(model && effortTiers.length ? [{ label: 'Effort', hint: chosenEffort ? effortLabel(chosenEffort) : 'App default', onSelect: toggleEffort }] : []),
  ]
  const appTrigger = (
    <button
      type="button"
      className="nc-meta"
      data-unset={!currentHarness || undefined}
      onClick={togglePicker('harness')}
      aria-haspopup="listbox"
      aria-expanded={picker?.kind === 'harness'}
      aria-label={`App: ${appName}`}
      data-picker="harness"
      disabled={phone && !available.length}
      title={hintHarness('App')}
    >
      <span className="nc-mobile-field-label">App</span>
      <span className="nc-provider" key={currentHarness?.id ?? 'none'}>
        <HarnessMark harness={currentHarness?.id} size={16} />
        {!compact && <span className="nc-provider-name">{appName}</span>}
      </span>
      {(phone || compact) && <CaretDown className="nc-picker-caret" size={phone ? 13 : 11} aria-hidden="true" />}
    </button>
  )
  const harnessPicker = (
    <>
      {appTrigger}
      {(picker?.kind === 'harness' || harnessLeaving) && (
        <PickerMenu
          label="App"
          portal
          place={phone || compact ? 'above' : 'below'}
          searchPlaceholder="Search apps"
          leaving={harnessLeaving}
          items={available.map((h) => ({ id: h.id, name: h.name, tag: appTag(h.id) }))}
          renderIcon={(h) => <HarnessMark harness={h.id} size={16} />}
          groups={null}
          selectedId={currentHarness?.id ?? ''}
          onChoose={(id) => {
            if (accountLost === 'app') setAskedAccount(null)
            if (id !== currentHarness?.id) {
              // Choosing by hand ends any setup still waiting for its App.
              pendingPreset.current = null
              setHarness(id)
              // An effort belongs to its App. A permission goes along by its meaning.
              setEffort(null)
              setPermission(movedPermission(chosenPermission, currentHarness, available.find((h) => h.id === id)))
            }
            leaveHarness('close')
          }}
          onClose={() => leaveHarness('close')}
          opener={picker?.opener}
          footer={
            paired ? null : <>
              <button
                type="button"
                onClick={() => leaveHarness('manage')}
              >
                Manage apps…
              </button>
              {accountsUsable && (
                <button type="button" onClick={() => leaveHarness('accounts')}>
                  Manage {harnessLabel(currentHarness)} accounts…
                </button>
              )}
            </>
          }
        />
      )}
    </>
  )

  // Codex signs in through its accounts window, where a ChatGPT plan can be added.
  const signInFromAccounts = providerAccounts && accountsHere.signIn === 'codex'
  const signsInHere = SIGNIN_HARNESSES.has(currentHarness?.id)
  // An App without accounts keeps the place once a choice was asked for there.
  const asksWithoutAccounts = !accountsUsable && Boolean(accountLost || (chosenHere && !sourceId))
  const holdsAccountSlot = providerAccounts || asksWithoutAccounts
  const accountTriggerLabel = accountNote
    ? `${accountNote.name ?? ''}${accountNote.text}. Choose account`
    : `${harnessLabel(currentHarness)} App account: ${chosenAccount.selected?.label ?? 'Choose account'}${planSelected ? ', ChatGPT plan' : ''}`
  const appAccountPicker = (providerAccounts ? !accountState.loading && !accountState.error : asksWithoutAccounts)
    && asksForAccountChoice(chosenAccount) && (
      <div className="nc-app-account">
        <button
          type="button"
          className="nc-account-trigger"
          aria-label={accountTriggerLabel}
          title={accountTriggerLabel}
          aria-haspopup="listbox"
          aria-expanded={accountPickerOpen}
          onClick={(event) => setPicker(accountPickerOpen ? null : {
            kind: 'account',
            accountKey,
            opener: event.currentTarget,
          })}
        >
          <UserCircle size={16} aria-hidden="true" />
          <span className="nc-account-name">
            <strong className={chosenAccount.selected ? 'pv' : undefined}>
              {accountNote
                ? <>{accountNote.name && <span className="pv">{accountNote.name}</span>}{accountNote.text}</>
                : chosenAccount.selected?.label ?? 'Choose account'}
            </strong>
          </span>
          <CaretDown size={13} aria-hidden="true" />
        </button>
        {accountPickerOpen && (
          <PickerMenu
            label="App account"
            portal
            hideSearch={chosenAccount.choices.length < 6}
            items={chosenAccount.choices.map(({ id, label, auth_kind }) => ({
              id, name: label, veiled: true, detail: auth_kind === CHATGPT_PLAN ? 'ChatGPT plan' : null,
            }))}
            selectedId={chosenAccount.selected?.id ?? ''}
            opener={picker.opener}
            onChoose={(id) => {
              setAskedAccount(null)
              setAccountSelection({ key: accountKey, id })
              rememberAppAccount(accountKey, id)
              // The App's default connection must not take over from this choice.
              if (sourceRef.current === null && appDefault) setSource(APP_SOURCE)
              setPicker(null)
            }}
            onClose={() => setPicker(null)}
            footer={<>
              {planSelected && <ChatGPTUsageLink />}
              {!paired && <button type="button" onClick={openAccounts}>Manage accounts…</button>}
            </>}
          />
        )}
      </div>
    )

  const accountSlot = holdsAccountSlot ? (
    <div className="nc-account-slot">
      {appAccountPicker}
      <p className="nc-account-said" role="status">{appAccountPicker && accountNote ? `${accountNote.name ?? ''}${accountNote.text}.` : ''}</p>
    </div>
  ) : null

  return (
    <div ref={viewRef} className={`newchat${phone ? ' is-phone' : ''}`} data-options-open={optionsOpen || undefined} data-home-state={mobileStatus?.kind}>
      {topRight}
      <div className="nc-welcome">
        {docked && <div className="nc-late-notes">{lateNotes}</div>}
        <h1 className="nc-greeting">
          {mobileStatus?.title ?? 'New chat'}
        </h1>
        {/* On a phone the account keeps its own spot under the greeting. */}
        {phone && accountSlot}
        {mobileStatus && (
          <div className="nc-mobile-guidance" role="status">
            <p>{mobileStatus.detail}</p>
            {mobileStatus.action && (
              <button
                type="button"
                onClick={mobileStatus.action === 'machine' ? openPicker('machine')
                  : mobileStatus.action === 'retry' ? () => setTargetRevision(revision => revision + 1)
                  : () => onOpen('machines')}
                data-picker={mobileStatus.action === 'machine' ? 'machine' : undefined}
              >
                {mobileStatus.action === 'retry' ? 'Try again'
                  : mobileStatus.action === 'machine' ? 'Choose a computer'
                  : mobileStatus.kind === 'no-apps' ? 'Manage Apps'
                  : mobileStatus.kind === 'disabled-apps' ? 'View computer' : 'Connect a computer'}
                <ArrowRight size={16} />
              </button>
            )}
          </div>
        )}
      </div>
      {clashing.map((c) => (
        <div className="nc-signin" key={c.name}>
          <div className="nc-signin-note">
            Two plugins named {c.name} are on ({c.ids.join(' and ')}). A Claude chat may mix up their
            commands.
          </div>
          {onOpenPlugins && (
            <button className="nc-signin-btn" onClick={onOpenPlugins}>
              Plugins
            </button>
          )}
        </div>
      ))}
      {/* Nothing to run a chat on: the screen says so once, where the task
          box is, rather than leaving a composer whose send button is dead
          for a reason nobody can see. No button here - the harness picker
          under the box is the one control that starts this, and a second
          "Install" that opened something else would be the dead control
          the console does not ship. */}
      {!phone && connection.state === 'connected' && !available.length && (
        <p className="nc-first-run" key="no-agent">
          No App is installed on this computer yet, so a chat has nowhere to run. Install one from
          the App picker under the box.
        </p>
      )}
      <div className="nc-above">
        <div className="nc-below" role="group" aria-label="Chat destination">
          {/* The project is picked, never typed: the registered projects
              on the machine the chat runs on, "No project" for a chat
              that belongs to none, and the one way to add - the picker's
              own Add project row opens the folder picker. */}
          <div className="nc-device">
            <button
              type="button"
              className="nc-meta"
              onClick={toggleProject}
              data-picker="project"
              aria-haspopup="listbox"
              aria-expanded={picker?.kind === 'project'}
              title={unresolvedProject ? projectBlocked : chosenProject ? (privacy ? 'The project this chat runs in' : workspace) : 'Starts in the home folder'}
            >
              <ProjectMark assigned={Boolean(chosenProject)} />
              <span className={chosenProject ? 'nc-context-label pv' : 'nc-context-label'} aria-live="polite">
                {chosenProject ? projectName(chosenProject) : projectLabel}
              </span>
              <CaretDown className="nc-context-caret" size={13} aria-hidden="true" />
            </button>
            {picker?.kind === 'project' && (
              <ProjectPicker
                projects={targetProjects}
                selectedId={projectId}
                // The list under this picker is the last one the daemon sent: a failed
                // fetch keeps it rather than showing none, so a machine mid-reconnect no
                // longer reads as a machine with no projects.
                note={projectPickerNote}
                onChoose={(id) => {
                  setProjectId(id)
                  pendingWorkspace.current = null
                  setPicker(null)
                }}
                onClose={() => setPicker(null)}
                opener={picker?.opener}
                onAdd={!missingMachine && !targetOffline && connection.state === 'connected'
                  ? () => {
                    setPicker(null)
                    setPicking(true)
                  }
                  : null
                }
              />
            )}
          </div>
          {cloudMode ? (
            <div className="nc-device">
              <button
                type="button"
                className="nc-meta"
                disabled={Boolean(lockedTarget)}
                onClick={openPicker('machine')}
                data-picker="machine"
                aria-haspopup={lockedTarget ? undefined : 'listbox'}
                aria-expanded={lockedTarget ? undefined : picker?.kind === 'machine'}
                title={targetOffline ? 'Offline' : missingMachine ? 'Choose a computer to run this chat' : 'Where the chat runs'}
              >
                <ComputerMark status={machineStatus} />
                <span className={targetItem && !targetItem.here ? 'nc-context-label pv' : 'nc-context-label'}>
                  {targetItem?.name ?? (target ? 'Computer unavailable' : 'Choose a computer')}{targetOffline ? ' (offline)' : ''}
                </span>
                {!lockedTarget && <CaretDown className="nc-context-caret" size={13} aria-hidden="true" />}
              </button>
              {!lockedTarget && picker?.kind === 'machine' && (
                <PickerMenu
                  label="Run on"
                  portal
                  place={phone ? 'above' : 'below'}
                  searchPlaceholder="Search machines"
                  items={machineOptions.map((m) => ({ ...m, id: m.id ?? 'here', veiled: !m.here }))}
                  groups={null}
                  selectedId={target ?? 'here'}
                  onChoose={(id) => chooseTarget(id === 'here' ? null : id)}
                  onClose={() => setPicker(null)}
                  opener={picker?.opener}
                  renderIcon={(m) => <ComputerMark status={m.here ? machineStatus : m.online ? 'online' : 'offline'} />}
                  renderSubline={(m) =>
                    m.here ? null : (
                      <span className="nc-item-sub">{m.online ? platformLabel(m.platform) : 'Offline'}</span>
                    )
                  }
                />
              )}
            </div>
          ) : (
            <div className="nc-device">
              <span className="nc-meta nc-context-static" title="Local chats run on this computer">
                <ComputerMark status={machineStatus} />
                <span className="nc-context-label">This computer</span>
              </span>
            </div>
          )}
          {botTarget && !paired && (
            <button
              type="button"
              className="nc-meta"
              onClick={() => setBotTarget(null)}
              title="Click to start a normal chat instead of a bot session"
            >
              <span className="nc-context-label">
                {botTarget.groupName || (botTarget.participantBotIds?.length ?? 0) > 1
                  ? `Group: ${botTarget.groupName ?? botTarget.name}${botTarget.participantBotIds?.length ? ` (${botTarget.participantBotIds.length} Bots)` : ''} ×`
                  : `Bot: ${botTarget.name} ×`}
              </span>
            </button>
          )}
          {!planSelected && inGit && workspace && !botTarget && (
            <button
              type="button"
              className="nc-meta nc-worktree"
              aria-pressed={worktree}
              data-on={worktree ? 'true' : undefined}
              onClick={() => setWorktree((on) => saveWorktreeChoice(!on))}
              title={worktree
                ? 'The chat works in a new git worktree on a branch of its own; your folder stays as it is'
                : 'The chat works in the project folder itself. Click to give it a worktree of its own'}
            >
              <GitBranch size={14} aria-hidden="true" />
              <span className="nc-context-label">{worktree ? 'New worktree' : 'Project folder'}</span>
            </button>
          )}
          {!phone && accountSlot}
        </div>
      </div>
      <div
        className={`nc-box${needsSignIn || usingApiKey ? ' nc-box--auth' : ''}${fast ? ' is-fast' : ''}`}
        ref={boxRef}
        onDragOver={attachInput.onDragOver}
        onDrop={attachInput.onDrop}
      >
        {(carryNote || selectionNote) && (
          <p className="nc-preset-note" role="status">
            {carryNote ?? selectionNote}
          </p>
        )}
        {menus.element}
        <AttachmentChips composerKey={composerKey} takesImages={takesImages} app={harnessLabel(currentHarness) ?? 'This app'} />
        <textarea
          {...menus.fieldProps}
          value={text}
          onFocus={takeInserter}
          onPaste={attachInput.onPaste}
          // Leaving the composer closes the / or @ list: a click somewhere
          // else in the window never moves the caret, so the caret's word
          // alone could not retire it and the menu hung over an unfocused box.
          onBlur={menus.dismiss}
          onChange={(e) => {
            setText(e.target.value)
            menus.track(e)
          }}
          onKeyUp={menus.track}
          onClick={menus.track}
          onKeyDown={(e) => {
            // The / and @ menus take their keys first.
            if (menus.onKeyDown(e)) return
            // A phone's keyboard Enter is a new line; the send button sends.
            if (e.key === 'Enter' && !e.shiftKey && !e.ctrlKey && !e.metaKey && !e.altKey && !phone) {
              e.preventDefault()
              start()
            }
          }}
          ref={inputRef}
          placeholder="Describe the task"
          aria-label="Describe the task"
          rows={phone ? 1 : undefined}
          autoFocus={!phone && focused && !reopenedAt}
          spellCheck={false}
        />
        {/* Said above the send control, where the person is looking when the
            button will not press: the same sentence the rule gives, carrying
            this message's size and the limit. */}
        {bound && (
          <p className="nc-bound" role="status">
            {bound}
          </p>
        )}
        <div className={`nc-foot${compact ? ' is-compact-composer' : ''}`}>
          <ComposerStart menus={menus}>{attachInput.button}</ComposerStart>
          <div className="nc-pickers">
            {harnessPicker}
            {modelsPending ? (
              <span className="nc-skeleton" aria-hidden="true" />
            ) : hasModel && (
              <>
                {canPickModel ? (
                  <button
                    type="button"
                    className="nc-meta nc-meta--picker"
                    onClick={openModelPicker}
                    aria-haspopup="listbox"
                    aria-expanded={picker?.kind === 'model'}
                    data-picker="model"
                    data-unset={!model || undefined}
                    title={hintModel(sourceName ? `Model from ${sourceName}` : 'Model')}
                  >
                    <span className="nc-mobile-field-label">Model</span>
                    <span className="nc-picker-value">
                      <span className="nc-control-label">{shownModelName ?? 'Default model'}</span>
                      {phone && <CaretDown className="nc-picker-caret" size={13} aria-hidden="true" />}
                    </span>
                  </button>
                ) : (
                  // No catalog to pick from, but the harness's own config
                  // says what a fresh chat runs - its words, shown as the
                  // fact it is. The wire's first-turn truth replaces it.
                  <span className="nc-meta nc-static" title="The model this app runs, from its own config">
                    <span className="nc-mobile-field-label">Model</span>
                    <span className="nc-control-label">{defaultLabel}</span>
                  </span>
                )}
                {(picker?.kind === 'model' || modelClosing) && (
                  <ModelPicker
                    app={currentHarness?.id}
                    appName={harnessLabel(currentHarness)}
                    appModels={appModelItems}
                    connections={connections}
                    sharing={sharing}
                    selected={{ model, source }}
                    canConnect={connectHere}
                    emptyLine={`Add models on ${targetItem?.name ?? 'that computer'}`}
                    note={borrowedModels ? BORROWED_MODELS : null}
                    onPick={pickModel}
                    onConnect={() => {
                      setPicker(null)
                      setAddingModels(true)
                    }}
                    onClose={closeModel}
                    place={phone || compact ? 'above' : 'below'}
                    leaving={modelClosing}
                    opener={picker?.opener}
                    footer={
                      catalogCapturedAt || offer || startsHere || startError ? (
                        <>
                          {startError && <span className="nc-catalog-age" role="alert">{startError}</span>}
                          {offer && (
                            <button type="button" onClick={startThere} aria-disabled={startSaving || undefined}>
                              {startSaving ? 'Saving…' : `Always start on ${offer.name}`}
                            </button>
                          )}
                          {startsHere && <span className="nc-catalog-age" role="status">New {harnessLabel(currentHarness)} chats start here</span>}
                          {catalogCapturedAt && (
                            <span className="nc-catalog-age" role="status">
                              {catalogError ?? `Captured ${relativeTime(catalogCapturedAt, Date.now())}`}
                            </span>
                          )}
                          {catalogCapturedAt && !target && (
                            <button type="button" onClick={refreshCatalog} disabled={catalogRefreshing}>
                              {catalogRefreshing ? 'Refreshing…' : 'Refresh'}
                            </button>
                          )}
                        </>
                      ) : null
                    }
                  />
                )}
              </>
            )}
            {model && effortTiers.length > 0 && (
              <div className="nc-effort-wrap">
                {!compact && <button
                  type="button"
                  className="nc-meta nc-meta--picker"
                  onClick={toggleEffort}
                  aria-haspopup="dialog"
                  aria-expanded={picker?.kind === 'effort'}
                  data-picker="effort"
                  title={hintEffort("The app's own effort tier")}
                >
                  <span className="nc-mobile-field-label">Effort</span>
                  <span className="nc-picker-value">
                    {!planSelected && fast && currentHarness?.fast_supported === true && (
                      <Lightning size={12} weight="fill" className="nc-effort-chip-fast" aria-hidden="true" />
                    )}
                    <EffortLabel text={phone && optionsOpen && !chosenEffort ? 'App default' : effortLabel(chosenEffort)} />
                    {phone && <CaretDown className="nc-picker-caret" size={13} aria-hidden="true" />}
                  </span>
                </button>}
                {(picker?.kind === 'effort' || effortLeaving) && (
                  <EffortSlider
                    tiers={effortTiers}
                    value={chosenEffort}
                    modelLabel={shownModelName ?? defaultLabel}
                    leaving={effortLeaving}
                    opener={picker?.opener}
                    fast={fast}
                    fastSupported={!planSelected && currentHarness?.fast_supported === true}
                    onEffort={setEffort}
                    onFast={toggleFast}
                    onPickModel={canPickModel ? () => openModelPicker() : null}
                    onClose={leaveEffort}
                  />
                )}
              </div>
            )}
            {phone && permissionPicker}
          </div>
          {phone && (
            <button
              type="button"
              className="nc-mobile-options"
              aria-label="Chat options"
              aria-expanded={optionsOpen}
              onClick={() => {
                // Keep an exiting menu's anchor until its animation retires it.
                if (picker?.kind === 'model') closeModel()
                else if (picker?.kind === 'harness') leaveHarness('close')
                else if (picker?.kind === 'permission') leavePermission()
                else if (picker?.kind === 'effort') leaveEffort()
                else setPicker(null)
                showPhoneOptions(!optionsOpen)
              }}
              title="Model, effort, permissions and saved setups"
            >
              <SlidersHorizontal size={20} aria-hidden="true" />
            </button>
          )}
          {phone && optionsOpen && <div className="nc-mobile-presets">{presetsRow}</div>}
          {compact && foldedOptions.length > 0 && <ComposerOptions
            label={`Chat options: ${foldedOptions.map((item) => `${item.label} ${item.hint}`).join(', ')}`}
            title={foldedOptions.map((item) => item.label).join(' and ')}
            items={foldedOptions} />}
          <div className="nc-send-group">
            {/* The buttons plugins add to the composer (dictation's
                microphone, say), beside the send button; a project's plugin
                only while its project is the one chosen. */}
            {allowsIntegrations(capabilities) && (
              <ComponentBoundary label="Plugin controls" fallback={null}>
                <PluginComposerButtons
                  inputRef={inputRef}
                  setText={setText}
                  composer={composerKey}
                  workspace={workspace}
                  actions={attachInput.pluginActions}
                  disabled={busy}
                />
              </ComponentBoundary>
            )}
            {/* What the agent may do without asking sits by the send button:
                the last thing to check before a message goes. */}
            {!phone && permissionPicker}
            <button className="nc-send" onClick={start} disabled={!canSend} aria-label="Start chat" title={sendWhy ?? (phone ? 'Start chat' : 'Start chat (Enter)')}>
              <ArrowUp size={18} weight="bold" aria-hidden="true" />
            </button>
          </div>
        </div>
      </div>
      <div className="nc-under">
        {/* The picked harness isn't signed in: one quiet row under the
            chatbox - its mark, the fact, and the way in. Not a card. */}
        {planSelected && <div className="nc-auth nc-auth--key nc-auth--plan">
          <UserCircle size={16} aria-hidden="true" />
          <p className="nc-auth-note">ChatGPT plan preview: chats stay on this computer. Coding tools and plugins are unavailable.</p>
          <ChatGPTUsageLink className="nc-auth-btn nc-auth-btn--quiet" />
        </div>}
        {providerAccounts && accountState.error && (
          <div className="nc-auth">
            <p className="nc-auth-note">Couldn’t load App accounts.</p>
            <button type="button" className="nc-auth-btn" onClick={accountState.refresh}>Retry</button>
          </div>
        )}
        {usingApiKey && !accountsBlocked && (
          <div className="nc-auth nc-auth--key">
            <p className="nc-auth-note">{harnessLabel(currentHarness)} is using an API key</p>
            {SIGNIN_HARNESSES.has(currentHarness.id) && (
              <button type="button" className="nc-auth-btn nc-auth-btn--quiet" onClick={() => setSignInFor(currentHarness.id)}>
                Sign in
              </button>
            )}
          </div>
        )}
        {needsSignIn && !accountsBlocked && (
          <div className="nc-auth">
            <HarnessMark harness={currentHarness.id} size={16} />
            <p className="nc-auth-note">
              <span className="nc-auth-name">{harnessLabel(currentHarness)}</span>
              {SIGNIN_HARNESSES.has(currentHarness.id) ? (
                <> isn’t signed in on {targetItem?.name ?? 'this computer'}. Send anyway if it uses its own key or a local model.</>
              ) : (
                <> isn’t signed in - it signs in through its own setup.</>
              )}
            </p>
            {(signsInHere || providerAccounts) && (
              <button type="button" className="nc-auth-btn" onClick={signInFromAccounts || !signsInHere ? openAccounts : () => setSignInFor(currentHarness.id)}>
                {signInFromAccounts || !signsInHere ? 'Add account' : 'Sign in'} <ArrowRight size={13} />
              </button>
            )}
          </div>
        )}
        {!phone && presetsRow}
        {!docked && lateNotes}
        <div className="nc-update-slot" data-open={appUpdate ? 'true' : undefined}>
          <div className="nc-update-inner">
            {appUpdate && (
              <div className={`nc-update${appUpdateError ? ' is-error' : ''}`} role="status">
                <HarnessMark harness={appUpdate.id} size={14} />
                <div className="nc-update-copy">
                  <span className="nc-update-label">
                    {appUpdateBusy
                      ? `Updating ${appUpdate.name}…`
                      : appUpdateError
                        ? `${appUpdate.name} update failed`
                        : `${appUpdate.name} needs an update`}
                  </span>
                  {!appUpdateBusy && !appUpdateError && appUpdate.version && appUpdate.latestVersion && (
                    <span className="nc-update-ver">{appUpdate.version} {'->'} {appUpdate.latestVersion}</span>
                  )}
                  {appUpdateError && <span className="nc-update-err">{appUpdateError}</span>}
                </div>
                <div className="nc-update-actions">
                  {appUpdate.canUpdate && !appUpdateError ? (
                    <button
                      type="button"
                      className="nc-update-btn"
                      disabled={appUpdateBusy}
                      onClick={runSelectedAppUpdate}
                    >
                      <ArrowsClockwise size={12} className={appUpdateBusy ? 'nc-spin' : undefined} aria-hidden="true" />
                      <span>{appUpdateBusy ? 'Updating…' : 'Update'}</span>
                    </button>
                  ) : (
                    <button
                      type="button"
                      className="nc-update-btn"
                      onClick={() => setManagingHarnesses(appUpdate.id)}
                    >
                      Open Apps
                    </button>
                  )}
                  <button
                    type="button"
                    className="nc-update-dismiss"
                    aria-label={`Dismiss ${appUpdate.name} update notice`}
                    disabled={appUpdateBusy}
                    onClick={() => dismissSelectedUpdate(appUpdate.dismissKey)}
                  >
                    <X size={12} weight="bold" aria-hidden="true" />
                  </button>
                </div>
              </div>
            )}
          </div>
        </div>
        {addProjectError && <p className="nc-error">{addProjectError}</p>}
        {!phone && targetOffline && <p className="nc-error"><span className="pv">{targetItem.name}</span> is offline.</p>}
        {picking && !missingMachine && !targetOffline && createPortal(
          <FolderPickerModal
            api={apiFor(target)}
            where={targetItem?.name ?? 'this computer'}
            start={workspace}
            onChoose={chooseProjectFolder}
            onClose={() => {
              setPicking(false)
              onAddProjectDone?.()
            }}
          />, document.body
        )}
        {connection.state === 'error' && <p className="nc-error">{connection.error}</p>}
        {sourceTrouble && !error && (
          <p className="nc-error mp-source-gone" role="status">
            {sourceTrouble}
            <button type="button" onClick={openModelPicker}>Choose another model</button>
          </p>
        )}
        {showHelp && (
          <HelpModal
            app={harnessLabel(currentHarness) ?? 'this App'}
            own={ownCommands({ inChat: false, cloud: cloudReady })}
            commands={menus.commands}
            onClose={() => setShowHelp(false)}
          />
        )}
        {error && <p className="nc-error">{error}</p>}
        {signInFor && createPortal(
          <SignInModal
            harnessId={signInFor}
            deviceId={target}
            signInMethods={harnessList?.find((row) => row.id === signInFor)?.sign_in_methods}
            app={harnessList?.find((row) => row.id === signInFor)}
            web={web}
            onDone={() => {
              setSignInFor(null)
              reloadAppSetup()
            }}
          />, document.body
        )}
        {managingHarnesses && !paired && createPortal(
          <HarnessManagerModal
            web={web}
            initialDeviceId={target}
            initialHarnessId={typeof managingHarnesses === 'string' ? managingHarnesses : null}
            onClose={() => {
              setManagingHarnesses(false)
              reloadAppSetup()
            }}
          />, document.body
        )}
        {addingModels && currentHarness && createPortal(
          <AddModels web={web} onAdded={takeAdded} onClose={() => setAddingModels(false)} />, document.body
        )}

      </div>
    </div>
  )
}
