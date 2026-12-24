// The model menu of both composers: the App's own models and the person's
// connected ones, in the one dropdown engine. A pick is a model and its source
// together, and it applies as it is made: a reply that is running goes on, and
// the next message uses the pick.

import { useState } from 'react'
import { Plus } from '@phosphor-icons/react'
import PickerMenu from '../PickerMenu.jsx'
import {
  APP_SOURCE, CONNECT_ROW, YOUR_SECTION, loadCollapsed, modelSections, openingSections, pickedModel,
  saveCollapsed,
} from './model-sections.js'
import './model-picker.css'

/// `connections` is the machine's list, or null while it has none to give (an
/// older RMA, a paired phone), which leaves the App's own list as it was.
/// `inChat`: the pick is for a chat that has started.
export default function ModelPicker({
  app, appName, appModels, connections, sharing = null, selected, inChat = false, revealYours = false,
  canConnect, emptyLine, onPick, onConnect, onClose, ...menu
}) {
  const [collapsed, setCollapsed] = useState(() => {
    const open = openingSections(loadCollapsed(app), selected.source)
    return revealYours ? { ...open, [YOUR_SECTION]: false } : open
  })
  const { items, groups, selectedId } = modelSections({
    app, appName, appModels, connections, sharing, selected, collapsed, canConnect, emptyLine,
    inChat,
  })

  const choose = (id) => {
    if (id === CONNECT_ROW) {
      onConnect()
      return
    }
    // Without sections the list is the App's own, and so is every pick. It says
    // so: a default connection that is still loading must not replace it.
    const pick = groups ? pickedModel(items, id) : { model: id, source: APP_SOURCE }
    if (!pick) return
    onPick({ ...pick, source: pick.source ?? APP_SOURCE })
  }

  return (
    <PickerMenu
      {...menu}
      label="Model"
      searchPlaceholder="Search models"
      portal
      compact
      items={items}
      groups={groups}
      collapsible={groups ? {
        state: collapsed,
        onToggle: (section, folded) => {
          setCollapsed({ ...collapsed, [section]: folded })
          // Only this press is remembered, not what opening the menu unfolded.
          saveCollapsed(app, { ...loadCollapsed(app), [section]: folded })
        },
      } : null}
      selectedId={selectedId}
      onChoose={choose}
      onClose={onClose}
      renderIcon={(item) => (item.action ? <Plus size={14} aria-hidden="true" /> : null)}
    />
  )
}
