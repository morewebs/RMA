import { CaretDown } from '@phosphor-icons/react'
import PickerMenu from './PickerMenu.jsx'
import { useAnchoredPicker } from './use-anchored-picker.js'

export default function AppSelectField({ label, value, options, onChange, mono = false }) {
  const picker = useAnchoredPicker('app-setting')
  const items = options.map((opt) =>
    typeof opt === 'string'
      ? { id: opt, name: opt }
      : { id: String(opt.id ?? ''), name: String(opt.label ?? opt.name ?? opt.id ?? '') },
  )
  const selectedId = String(value ?? '')
  const current = items.find((item) => item.id === selectedId) ?? items[0]

  return (
    <>
      <button
        type="button"
        className={`dv-as-select-btn${mono ? ' pv' : ''}`}
        aria-label={label}
        {...picker.trigger('choice')}
      >
        <span>{current?.name ?? ''}</span>
        <CaretDown size={13} aria-hidden="true" />
      </button>
      {picker.isOpen('choice') && (
        <PickerMenu
          label={label}
          hideSearch={items.length < 7}
          items={items}
          groups={null}
          selectedId={selectedId}
          onChoose={(id) => {
            picker.close()
            onChange(id)
          }}
          {...picker.menu}
        />
      )}
    </>
  )
}
