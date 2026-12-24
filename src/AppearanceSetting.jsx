import { useId } from 'react'
import { APPEARANCES } from './settings.js'
import './settings-controls.css'

const LABELS = { system: 'System', light: 'Light', dark: 'Dark' }
const LOOKS = { system: ['light', 'dark'], light: ['light'], dark: ['dark'] }

export default function AppearanceSetting({ value, onChange }) {
  const group = useId()
  return (
    <div className="pn-row pn-row--stack" data-stg="appearance-theme">
      <div>
        <div className="pn-name">Color theme</div>
        <div className="pn-detail">System follows your device.</div>
      </div>
      <div className="thm-choices" role="radiogroup" aria-label="Color theme">
        {APPEARANCES.map((id) => (
          <label key={id} className="thm-choice">
            <input type="radio" name={group} checked={id === value} onChange={() => onChange(id)} />
            <span className="thm-shot" aria-hidden="true">
              {LOOKS[id].map((look) => <span key={look} className="thm-look" data-look={look} />)}
            </span>
            <span>{LABELS[id]}</span>
          </label>
        ))}
      </div>
    </div>
  )
}
