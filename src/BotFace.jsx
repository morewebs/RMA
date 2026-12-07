import { useId } from 'react'
import { botFace, isFaceAvatar } from './bot-faces.js'

export default function BotFace({ botId, avatar, className = '', dim = false, showMark = false }) {
  const paint = useId()
  const { light, dark, shape, eyes } = botFace(botId, avatar)
  return (
    <span className={`bt-face ${className}${dim ? ' is-dim' : ''}`} style={{ '--face-light': light }} aria-hidden="true">
      <svg viewBox="0 0 80 80" fill="none" focusable="false">
        <defs>
          <linearGradient id={paint} x1="22" y1="14" x2="57" y2="71" gradientUnits="userSpaceOnUse">
            <stop stopColor={light} />
            <stop offset="1" stopColor={dark} />
          </linearGradient>
        </defs>
        <path d={shape} fill={dark} transform="translate(0 5)" />
        <path d={shape} fill={`url(#${paint})`} />
        <path d="M17 36c2-9 9-13 23-13s21 4 23 13l-1 9c-1 10-9 12-22 12s-21-2-22-12Z" fill="#201c2b" />
        <path d="M23 32c4-4 10-5 17-5s14 1 18 5" stroke={light} strokeOpacity=".29" strokeWidth="1.4" strokeLinecap="round" />
        <path className="bt-face-eyes" d={eyes} stroke="#fff7ff" strokeWidth="3.7" strokeLinecap="round" strokeLinejoin="round" />
        <path d="M35 62h10" stroke={light} strokeOpacity=".65" strokeWidth="1.4" strokeLinecap="round" />
      </svg>
      {showMark && avatar && !isFaceAvatar(avatar) && <small className="bt-face-mark pv">{avatar.slice(0, 4)}</small>}
    </span>
  )
}
