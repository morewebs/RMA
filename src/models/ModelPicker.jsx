// The model menu of both composers: the App's own models and the person's
// connected ones, in the one dropdown engine. A pick is a model and its source
// together. In a chat, moving to another source restarts the App, so that pick
// is asked about once, over the menu's lower edge, before anything changes.

import { useRef, useState } from 'react'
import { Plus } from '@phosphor-icons/react'
import PickerAsk from '../PickerAsk.jsx'
import PickerMenu from '../PickerMenu.jsx'
import {
  APP_SOURCE, CONNECT_ROW, YOUR_SECTION, connectionOf, loadCollapsed, modelSections, openingSections, pickedModel,
  saveCollapsed,
} from './model-sections.js'
import './model-picker.css'

const sameSource = (one, other) => connectionOf(one) === connectionOf(other)

/// `connections` is the machine's list, or null while it has none to give (an
/// older RMA, a paired phone), which leaves the App's own list as it was.
/// `chat` is { busy, mustStop } in an existing chat and null for one not started
/// yet: whether a reply is running, and whether any other model has to stop it.
/// `pendingId` opens the menu with that row already asked about.
export default function ModelPicker({
  app, appName, appModels, connections, sharing = null, selected, chat = null, pendingId = null, revealYours = false,
  canConnect, emptyLine, onPick, onConnect, onClose, ...menu
}) {
  const [collapsed, setCollapsed] = useState(() => {
    const open = openingSections(loadCollapsed(app), selected.source)
    return revealYours ? { ...open, [YOUR_SECTION]: false } : open
  })
  const [asking, setAsking] = useState(pendingId)
  const confirmRef = useRef(null)
  const { items, groups, selectedId } = modelSections({
    app, appName, appModels, connections, sharing, selected, collapsed, canConnect, emptyLine,
    inChat: Boolean(chat),
  })
  // The row asked about can stop working while the question is up.
  const pending = asking === null ? null : groups ? pickedModel(items, asking) : { model: asking, source: APP_SOURCE }
  const busy = Boolean(chat?.busy)

  const choose = (id) => {
    if (id === CONNECT_ROW) {
      onConnect()
      return
    }
    // Without sections the list is the App's own, and so is every pick. It says
    // so: a default connection that is still loading must not replace it.
    const pick = groups ? pickedModel(items, id) : { model: id, source: APP_SOURCE }
    if (!pick) return
    const moves = groups && !sameSource(pick.source, selected.source)
    if (chat && (moves || (chat.mustStop && id !== selectedId))) setAsking(id)
    else onPick(pick)
  }
  const cancel = () => {
    const search = confirmRef.current?.closest('.nc-menu')?.querySelector('.nc-search input')
    setAsking(null)
    search?.focus({ preventScroll: true })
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
      onBack={pending ? cancel : null}
      renderIcon={(item) => (item.action ? <Plus size={14} aria-hidden="true" /> : null)}
      overlay={pending && (
        <PickerAsk
          label="Change model"
          text={busy
            ? 'Stops this reply and keeps the conversation'
            : `Restarts ${appName} and keeps the conversation`}
          confirm={busy ? 'Stop and change' : 'Restart'}
          confirmRef={confirmRef}
          onConfirm={() => onPick({ ...pending, source: pending.source ?? APP_SOURCE }, { stop: busy })}
          onCancel={cancel}
        />
      )}
    />
  )
}
