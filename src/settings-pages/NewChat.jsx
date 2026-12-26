import { useEffect, useState } from 'react'
import { CaretDown } from '@phosphor-icons/react'
import { loadDefaults, saveDefaults } from '../defaults.js'
import { selectCatalogModel } from '../harness-carry.js'
import { NATIVE_SETTINGS_HARNESSES, pickable } from '../harness-manager.js'
import { appTag } from '../harness-names.js'
import { modelDisplayName, prettyModelName } from '../model-display.js'
import { modelMaker } from '../model-maker.js'
import { ModelMark } from '../model-marks.jsx'
import { permissionModeItems, resolvePermissionWord } from '../permission-modes.js'
import { permissionPickerIcon } from '../PermissionIcon.jsx'
import PickerMenu from '../PickerMenu.jsx'
import { useConsole } from '../state/console.jsx'
import { useAnchoredPicker } from '../use-anchored-picker.js'
import Page from './Page.jsx'
import { useEachVisit, usePageReport, useShell } from './shell.js'

export default function NewChat() {
  const { open } = useShell()
  const { connection, capabilities, modelsFor } = useConsole()
  const available = (capabilities?.harnesses ?? []).filter(pickable)
  const [defaults, setDefaults] = useState(() => loadDefaults())
  const [models, setModels] = useState([])
  const menus = useAnchoredPicker('settings')
  useEachVisit(() => menus.close())
  const defaultHarness = available.find((h) => h.id === defaults.harness) ?? available[0] ?? null

  // The model row only renders where the default harness advertises -
  // the same rule the composer holds.
  useEffect(() => {
    let active = true
    if (!defaultHarness) {
      setModels([])
      return
    }
    modelsFor(defaultHarness.id).then((catalog) => {
      if (!active) return
      const availableModels = Array.isArray(catalog) ? catalog : []
      setModels(availableModels)
      const stored = loadDefaults()
      const picked = selectCatalogModel(availableModels, stored.model)
      if (picked != null && picked !== stored.model) {
        const next = { model: picked }
        saveDefaults(next)
        setDefaults({ ...stored, ...next })
      }
    }).catch(() => {
      // A list that did not load leaves the row as it was and the saved
      // default untouched; the next connection change asks again.
    })
    return () => {
      active = false
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [defaultHarness?.id, connection.state])

  const set = (partial) => {
    saveDefaults(partial)
    setDefaults(loadDefaults())
    menus.close()
  }

  // The effort row offers only the default model's own tiers - the same
  // rule the composer holds. A default model without tiers, or a saved
  // tier the model doesn't offer, means no row: never a dead selection.
  const defaultModel =
    models.find((m) => m.model === defaults.model) ??
    models.find((m) => m.is_default) ??
    null
  const resolvedModelName = defaultModel?.resolved_model && defaultModel.resolved_model !== defaultModel.model
    ? modelDisplayName(models, defaultModel.resolved_model, defaultHarness?.id)
    : null
  const defaultModelMaker = modelMaker(defaultHarness?.id, defaultModel?.model, defaultModel?.resolved_model)
  const effortTiers = defaultModel?.reasoning_efforts ?? []
  const savedEffort = defaults.efforts?.[defaultHarness?.id] ?? null
  const chosenEffort = effortTiers.includes(savedEffort) ? savedEffort : null
  // The permission row offers only the default harness's own words -
  // the same rule the composer holds. No words, no row. The saved word is
  // shown only while the harness still offers it, so a word from another
  // harness reads as unset rather than as a choice that would not apply.
  const permissionWords = defaultHarness?.permission_modes ?? []
  const permissionItems = permissionModeItems(permissionWords)
  const defaultPermission = resolvePermissionWord(permissionWords, defaultHarness?.default_permission)
  const savedPermission = defaults.permissions?.[defaultHarness?.id] ?? null
  const chosenPermission = resolvePermissionWord(permissionWords, savedPermission)
  const chosenPermissionOption = permissionItems.find((item) => item.id === chosenPermission) ?? null

  usePageReport('new-tasks', {
    absent: [
      !models.length && 'new-tasks-model',
      !effortTiers.length && 'new-tasks-effort',
      !permissionWords.length && 'new-tasks-permission',
    ],
    busy: menus.anyOpen,
  })

  return (
    <Page
      id="new-tasks"
      title="New chat defaults"
      lead="What a new chat starts with. You can still change it before your first message."
      machine
    >
      <div className="pn-list pn-list--tight">
        <div className="pn-row" data-stg="new-tasks-harness">
          <div>
            <div className="pn-name">App</div>
            <div className="pn-detail">Which coding app runs the chat.</div>
          </div>
          <button
            type="button"
            className="pn-btn"
            data-unset={!defaultHarness || undefined}
            {...menus.trigger('harness')}
          >
            {defaultHarness?.name ?? 'No app installed'}
            <CaretDown size={12} aria-hidden="true" />
          </button>
          {menus.isOpen('harness') && (
            <PickerMenu
              label="App"
              searchPlaceholder="Search apps"
              items={available.map((h) => ({ id: h.id, name: h.name, tag: appTag(h.id) }))}
              groups={null}
              selectedId={defaultHarness?.id ?? ''}
              onChoose={(id) => set({ harness: id, model: null })}
              {...menus.menu}
            />
          )}
        </div>
        {models.length > 0 && (
          <div className="pn-row" data-stg="new-tasks-model">
            <div>
              <div className="pn-name">Model</div>
              <div className="pn-detail">
                {resolvedModelName ? `Currently uses ${resolvedModelName}.` : 'Which model answers in the chat.'}
              </div>
            </div>
            <button
              type="button"
              className="pn-btn stg-model-choice"
              {...menus.trigger('model')}
            >
              {defaultModelMaker && <ModelMark maker={defaultModelMaker} size={14} />}
              {defaults.model && models.some((m) => m.model === defaults.model)
                ? modelDisplayName(models, defaults.model, defaultHarness?.id)
                : 'App default'}
              <CaretDown size={12} aria-hidden="true" />
            </button>
            {menus.isOpen('model') && (
              <PickerMenu
                label="Model"
                searchPlaceholder="Search models"
                compact
                items={models.map((m) => ({
                  id: m.model,
                  name: prettyModelName(m.display_name ?? m.model, defaultHarness?.id),
                  resolved_model: m.resolved_model,
                }))}
                groups={null}
                selectedId={defaults.model ?? ''}
                onChoose={(id) => set({ model: id })}
                {...menus.menu}
                renderIcon={(m) => (
                  <ModelMark maker={modelMaker(defaultHarness?.id, m.id, m.resolved_model)} size={14} />
                )}
                footer={
                  NATIVE_SETTINGS_HARNESSES.has(defaultHarness?.id) ? (
                    <button
                      type="button"
                      onClick={() => {
                        menus.close()
                        open('harnesses', `harness-${defaultHarness.id}`)
                      }}
                    >
                      Manage providers &amp; models…
                    </button>
                  ) :
                  <button
                    type="button"
                    onClick={() => {
                      menus.close()
                      open('models')
                    }}
                  >
                    Manage models…
                  </button>
                }
              />
            )}
          </div>
        )}
        {effortTiers.length > 0 && (
          <div className="pn-row" data-stg="new-tasks-effort">
            <div>
              <div className="pn-name">Effort</div>
              <div className="pn-detail">How much reasoning the model does before answering.</div>
            </div>
            <button
              type="button"
              className="pn-btn"
              {...menus.trigger('effort')}
            >
              {chosenEffort ?? 'App default'}
              <CaretDown size={12} aria-hidden="true" />
            </button>
            {menus.isOpen('effort') && (
              <PickerMenu
                label="Effort"
                searchPlaceholder="Search efforts"
                items={effortTiers.map((t) => ({ id: t, name: t }))}
                groups={null}
                selectedId={chosenEffort ?? ''}
                onChoose={(id) =>
                  set({ efforts: { ...defaults.efforts, [defaultHarness.id]: id } })
                }
                {...menus.menu}
              />
            )}
          </div>
        )}
        {permissionItems.length > 0 && (
          <div className="pn-row" data-stg="new-tasks-permission">
            <div>
              <div className="pn-name">Permission</div>
              <div className="pn-detail">
                When the app must ask before taking an action.
              </div>
            </div>
            <button
              type="button"
              className="pn-btn"
              {...menus.trigger('permission')}
            >
              {chosenPermissionOption?.name ?? 'App default'}
              <CaretDown size={12} aria-hidden="true" />
            </button>
            {menus.isOpen('permission') && (
              <PickerMenu
                label="Permission"
                wide
                hideSearch
                items={permissionItems}
                groups={null}
                selectedId={chosenPermission ?? ''}
                onChoose={(id) =>
                  set({ permissions: { ...defaults.permissions, [defaultHarness.id]: id } })
                }
                {...menus.menu}
                renderIcon={permissionPickerIcon}
                renderSubline={(item) =>
                  item.id === defaultPermission ? (
                    <span className="nc-item-sub">
                      {defaultHarness?.name} runs this by default
                    </span>
                  ) : null
                }
              />
            )}
          </div>
        )}
      </div>
    </Page>
  )
}
