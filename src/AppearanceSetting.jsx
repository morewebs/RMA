import PickerMenu from './PickerMenu.jsx'
import { useAnchoredPicker } from './use-anchored-picker.js'
import { APPEARANCES } from './settings.js'

const LABELS = { system: 'System', light: 'Light', dark: 'Dark' }
const items = APPEARANCES.map((id) => ({ id, name: LABELS[id] }))

export default function AppearanceSetting({ value, onChange }) {
  const picker = useAnchoredPicker('theme')
  return (
    <div className="pn-row" data-stg="appearance-theme">
      <div>
        <div className="pn-name">Color theme</div>
        <div className="pn-detail">System follows your device appearance.</div>
      </div>
      <button type="button" className="pn-btn" aria-label={'Color theme: ' + LABELS[value]} {...picker.trigger('appearance')}>
        {LABELS[value]}
      </button>
      {picker.isOpen('appearance') && (
        <PickerMenu label="Color theme" items={items} selectedId={value} hideSearch
          onChoose={(id) => { picker.close(); onChange(id) }} {...picker.menu} />
      )}
    </div>
  )
}
