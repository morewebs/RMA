import { useEffect, useRef } from 'react'
import { t } from '../i18n/index.js'
import { drawLookIcon } from './icon.js'
import { lookName, looks } from './looks/library.js'
import { choices, PREFIX, wornId } from './looks/state.js'

const ICON = 40

function Tile({ choice, current, onTry, onChoose }) {
  const ref = useRef(null)
  const id = wornId(choice)
  const name = choice === 'auto' ? t('Auto (seasons)') : choice === 'none' ? t('None') : lookName(choice.slice(PREFIX.length))

  // Drawn once; only Auto's picture changes, when the season does.
  useEffect(() => {
    if (ref.current) drawLookIcon(ref.current, ICON, id ? looks.find(id) : null)
  }, [id])

  return (
    <button
      type="button"
      className="lk-tile"
      title={name}
      aria-label={name}
      aria-pressed={current}
      onPointerEnter={() => onTry(choice)}
      onPointerLeave={() => onTry(null)}
      onFocus={() => onTry(choice)}
      onBlur={() => onTry(null)}
      onClick={() => onChoose(choice)}
    >
      <canvas ref={ref} className="lk-icon" aria-hidden="true" />
      {choice === 'auto' && <span className="lk-auto" aria-hidden="true">{t('Auto')}</span>}
    </button>
  )
}

export default function LooksGrid({ choice, ids, onTry, onChoose }) {
  return (
    <div className="lk-grid" role="group" aria-label={t('Looks')}>
      {choices(ids).map((value) => (
        <Tile key={value} choice={value} current={value === choice} onTry={onTry} onChoose={onChoose} />
      ))}
    </div>
  )
}
