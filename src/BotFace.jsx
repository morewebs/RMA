import { botFace, isFaceAvatar } from './bot-faces.js'

export default function BotFace({ botId, avatar, tint, className = '', dim = false, showMark = false }) {
  const face = botFace(botId, avatar)
  const { shape } = face
  const color = tint ?? face.color
  return (
    <span className={`bt-face ${className}${dim ? ' is-dim' : ''}`} aria-hidden="true">
      <svg viewBox="0 0 32 32" fill="none" focusable="false">
        <path d={shape} fill={color} stroke={color} strokeLinejoin="round" />
        <path d="M16 12l1 4m6-6 1 4" stroke="#111" strokeWidth="2.4" strokeLinecap="round" />
      </svg>
      {showMark && avatar && !isFaceAvatar(avatar) && <small className="bt-face-mark pv">{avatar.slice(0, 4)}</small>}
    </span>
  )
}
