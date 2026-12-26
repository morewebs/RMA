// How hard the chosen model works, under the list of models. A change here
// applies as it is made, and the menu stays open.

import { useState } from 'react'
import { Lightning } from '@phosphor-icons/react'
import { EffortTrack } from '../EffortPicker.jsx'
import { effortPanelLabel } from '../effort-picker.js'
import './model-controls.css'

/// `effort` is { tiers, value, set } and `fast` { on, set }, each null where
/// the model has none.
export default function ModelControls({ effort, fast, rangeRef }) {
  const [preview, setPreview] = useState(() => effort?.tiers.indexOf(effort.value) ?? -1)
  return (
    <div className="mc" role="group" aria-label={effort ? 'Effort' : 'Speed'}>
      <div className="mc-head">
        {effort && <span>Effort</span>}
        {effort && <strong>{effortPanelLabel(effort.tiers, preview)}</strong>}
        {fast && (
          <button type="button" className="mc-fast" aria-pressed={fast.on} onClick={() => fast.set(!fast.on)}>
            <Lightning size={13} weight={fast.on ? 'fill' : 'regular'} aria-hidden="true" />
            Fast
          </button>
        )}
      </div>
      {effort && <EffortTrack tiers={effort.tiers} value={effort.value} onEffort={effort.set} onPreview={setPreview} rangeRef={rangeRef} />}
    </div>
  )
}
