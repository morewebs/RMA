// Settings > Worker chats: what a chat's agent may do with other chats. An agent
// can start workers - on any installed harness - and wait for their
// reports; these are the user's limits, kept by the daemon on this
// computer and enforced there, so no agent can talk past them.

import { CaretDown, Check } from '@phosphor-icons/react'
import { useCallback, useEffect, useId, useState } from 'react'
import PickerMenu from './PickerMenu.jsx'
import Toggle from './Toggle.jsx'
import { SettingsFold } from './settings-controls.jsx'
import { useConsole } from './state/console.jsx'
import { errorCopy } from './error-copy.js'
import { harnessName } from './harness-names.js'
import { pickable } from './harness-manager.js'
import { permissionChoices, permissionModeItems, permissionModeLabel, resolvePermissionWord } from './permission-modes.js'
import { permissionPickerIcon } from './PermissionIcon.jsx'
import { otherMachines } from './cloud.js'
import { ANSWERS, answerFor, answerPatch, answersLine } from './worker-machines.js'
import './devices.css'
import './panels.css'
import './team.css'

const DEFAULT_WORD = '__default'
const WORKSPACES = [
  { id: 'inherit', name: 'Shared folder', detail: 'Workers use the same folder as their lead.' },
  { id: 'worktree', name: 'Isolated Git worktree', detail: 'Each worker gets its own checkout and branch in Git projects.' },
]

const levels = (n) => `${n} level${n === 1 ? '' : 's'}`
const workers = (n) => `${n} worker${n === 1 ? '' : 's'}`

export default function AgentsSection() {
  const { api, capabilities, devices, thisDevice, machineId } = useConsole()
  const [settings, setSettings] = useState(null)
  const [error, setError] = useState(null)
  const [picker, setPicker] = useState(null)
  const id = useId()
  const closePicker = useCallback(() => setPicker(null), [])
  const installed = (capabilities?.harnesses ?? []).filter(pickable)

  useEffect(() => {
    let cancelled = false
    setError(null)
    if (api?.ready === false) {
      setSettings(null)
      setError('No computer is online right now.')
      return undefined
    }
    api
      .agentSettings()
      .then((value) => {
        if (!cancelled) {
          setError(null)
          setSettings(value)
        }
      })
      .catch((err) => {
        if (!cancelled) setError(errorCopy(err))
      })
    return () => {
      cancelled = true
    }
  }, [api])

  const change = async (patch) => {
    setError(null)
    setPicker(null)
    try {
      setSettings(await api.setAgentSettings(patch))
    } catch (err) {
      setError(errorCopy(err))
    }
  }

  if (!settings) {
    return (
      <>
        {error ? <p className="pn-error" role="status">{error}</p> : <p className="pn-empty" role="status">Loading worker settings…</p>}
      </>
    )
  }

  // None picked means every installed harness.
  const allowed = settings.harnesses.length
    ? settings.harnesses
    : installed.map((h) => h.id)
  const toggleHarness = (id) => {
    const next = allowed.includes(id) ? allowed.filter((x) => x !== id) : [...allowed, id]
    if (next.length === 0) return
    change({ harnesses: next.length === installed.length ? [] : next })
  }

  const pickerRow = ({ kind, label, veiled = false, detail, value, items, selectedId, onChoose, wide, renderIcon, renderSubline }) => (
    <div className="pn-row stg-agents-choice" key={kind}>
      <div>
        <div className={veiled ? 'pn-name pv' : 'pn-name'} id={`${id}-${kind}`}>{label}</div>
        {detail && <div className="pn-detail" id={`${id}-${kind}-detail`}>{detail}</div>}
      </div>
      <button
        type="button"
        className="pn-btn stg-agents-picker"
        data-picker={kind}
        onClick={({ currentTarget }) => setPicker(picker?.kind === kind ? null : { kind, opener: currentTarget })}
        aria-haspopup="listbox"
        aria-expanded={picker?.kind === kind}
        aria-labelledby={`${id}-${kind} ${id}-${kind}-value`}
        aria-describedby={detail ? `${id}-${kind}-detail` : undefined}
      >
        <span id={`${id}-${kind}-value`}>{value}</span>
        <CaretDown size={12} aria-hidden="true" />
      </button>
      {picker?.kind === kind && (
        <PickerMenu
          key={kind}
          label={label}
          hideSearch
          items={items}
          selectedId={selectedId}
          onChoose={onChoose}
          onClose={closePicker}
          opener={picker.opener}
          align="right"
          wide={wide}
          renderIcon={renderIcon}
          renderSubline={renderSubline}
        />
      )}
    </div>
  )

  const numberRow = (kind, label, detail, words, max, min = 1) => pickerRow({
    kind,
    label,
    detail,
    value: words(settings[kind]),
    items: Array.from({ length: max - min + 1 }, (_, i) => ({
      id: String(min + i),
      name: words(min + i),
    })),
    selectedId: String(settings[kind]),
    onChoose: (id) => change({ [kind]: Number(id) }),
  })

  const toggleRow = (key, label, detail) => (
    <div className="pn-row">
      <div>
        <div className="pn-name">{label}</div>
        <div className="pn-detail">{detail}</div>
      </div>
      <Toggle checked={Boolean(settings[key])} onChange={() => change({ [key]: !settings[key] })} label={label} />
    </div>
  )

  const workspace = WORKSPACES.find(({ id }) => id === settings.default_workspace) ?? WORKSPACES[0]
  // The machine these settings belong to is where its agents already are. One
  // from before this setting does not send it.
  const elsewhere = settings.machines ? otherMachines(devices, thisDevice, machineId ?? thisDevice) : []
  const permissionApps = installed.filter((app) => permissionModeItems(app.permission_modes).length > 0)

  return (
    <>
      <div className="pn-list pn-list--tight">
        {toggleRow(
          'tools',
          'Let chats start worker chats',
          'Agents on this machine can start worker chats. You can open, steer or stop them from the sidebar.',
        )}
      {settings.tools && (
        <>
          <SettingsFold title="Team limits"
            detail={`${levels(settings.max_depth)}, up to ${workers(settings.max_children)} per agent and ${settings.max_live} per team.`}>
            {numberRow(
              'max_depth',
              'Worker levels',
              'Direct workers are level 1. Workers they start are level 2.',
              levels,
              4,
            )}
            {numberRow(
              'max_children',
              'Workers per agent',
              'How many direct workers one agent can run at once.',
              workers,
              8,
            )}
            {numberRow(
              'max_live',
              'Workers per team',
              'Across all levels. This limit can’t be lower than the per-agent limit.',
              workers,
              16,
              settings.max_children,
            )}
          </SettingsFold>
          <SettingsFold title="Worker behavior" detail={`${workspace.name}. ${settings.stop_with_lead ? 'Workers stop with their lead.' : 'Workers go on when their lead stops.'}`}>
            {pickerRow({
              kind: 'default_workspace',
              label: 'Default worker workspace',
              detail: 'Worktrees give each worker its own checkout and branch in Git projects.',
              value: workspace.name,
              items: WORKSPACES,
              selectedId: workspace.id,
              onChoose: (id) => change({ default_workspace: id }),
              wide: true,
            })}
            {toggleRow(
              'stop_with_lead',
              'Stop workers with their lead',
              'Stopping a chat also stops its running workers.',
            )}
            {toggleRow(
              'sideways',
              'Allow messages between workers',
              'Workers with the same lead can message each other directly.',
            )}
            {toggleRow(
              'compact_tools',
              'Compact agent tools',
              'Use two shared worker tools to leave more room for chat context.',
            )}
          </SettingsFold>

          {installed.length > 0 && (
            <SettingsFold title="Apps and permissions" detail={settings.harnesses.length
              ? `Workers may use ${allowed.map(harnessName).join(', ')}.` : 'Workers may use every installed App.'}>
                <div className="pn-row pn-row--stack">
                  <div>
                    <div className="pn-name" id={`${id}-apps`}>Apps workers may use</div>
                    <div className="pn-detail">All installed Apps are allowed by default. Keep at least one selected.</div>
                  </div>
                  <div className="stg-agents-harnesses" role="group" aria-labelledby={`${id}-apps`}>
                    {installed.map((app) => {
                      const selected = allowed.includes(app.id)
                      const last = selected && allowed.length === 1
                      return (
                        <button
                          key={app.id}
                          type="button"
                          className={selected ? 'pn-btn on' : 'pn-btn'}
                          onClick={() => toggleHarness(app.id)}
                          aria-pressed={selected}
                          disabled={last}
                          title={last ? 'Workers need at least one App.' : undefined}
                        >
                          <Check size={12} weight="bold" aria-hidden="true" />
                          {harnessName(app.id)}
                        </button>
                      )
                    })}
                  </div>
                </div>
                {permissionApps.length > 0 && (
                  <div className="pn-row">
                    <div>
                      <div className="pn-name">Worker permissions</div>
                      <div className="pn-detail">What workers can do without asking. Approval requests appear in the worker’s own chat. Workers follow the main chat’s permission unless you choose another here.</div>
                    </div>
                  </div>
                )}
                {permissionApps.map((app) => {
                  const name = harnessName(app.id)
                  // Modes of an App's own, like Kilo Code's agents, have no match
                  // in the main chat, so its workers start on the App's default.
                  const own = app.permission_modes?.some((row) => row?.native === true)
                  const unset = own ? `${name} default` : 'Same as main chat'
                  const defaultWord = own ? resolvePermissionWord(app.permission_modes, app.default_permission) : null
                  const word = resolvePermissionWord(app.permission_modes, settings.permissions?.[app.id])
                  const rows = permissionChoices(app.permission_modes, word)
                  const wordLabel = word && permissionModeLabel(app.permission_modes, word)
                  return pickerRow({
                    kind: `permission:${app.id}`,
                    label: name,
                    value: wordLabel ?? unset,
                    items: [{ id: DEFAULT_WORD, name: unset }, ...rows],
                    selectedId: word ?? DEFAULT_WORD,
                    onChoose: (id) => {
                      const next = { ...settings.permissions }
                      if (id === DEFAULT_WORD) delete next[app.id]
                      else next[app.id] = id
                      change({ permissions: next })
                    },
                    wide: true,
                    renderIcon: permissionPickerIcon,
                    renderSubline: (item) => item.id === defaultWord ? (
                      <span className="nc-item-sub">{name} runs this by default</span>
                    ) : null,
                  })
                })}
            </SettingsFold>
          )}
          {elsewhere.length > 0 && (
            <SettingsFold title="Workers on other machines" detail={answersLine(settings.machines, elsewhere)}>
              {elsewhere.map((machine) => {
                const answer = answerFor(settings.machines, machine.id)
                return pickerRow({
                  kind: `machine:${machine.id}`,
                  label: machine.name,
                  veiled: true,
                  value: ANSWERS.find((row) => row.id === answer).name,
                  items: ANSWERS,
                  selectedId: answer,
                  onChoose: (next) => change(answerPatch(machine.id, next)),
                  wide: true,
                })
              })}
            </SettingsFold>
          )}
        </>
      )}
      </div>
      {error && <p className="pn-error" role="status">{error}</p>}
    </>
  )
}
