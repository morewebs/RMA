// The shape and the colour of a bot's face, as two rows of buttons.

import BotFace from './BotFace.jsx'
import { BOT_FACES, FACE_COLOURS, faceAvatar, faceColour } from './bot-faces.js'

export default function BotFacePicker({ face, onPick }) {
  const colour = faceColour(face)
  return (
    <div className="bt-face-picker">
      <div className="bt-face-row" role="group" aria-label="Shape">
        {BOT_FACES.map((each) => (
          <button key={each.id} type="button" className="bt-face-choice" aria-label={each.name} title={each.name}
            aria-pressed={face.id === each.id} onClick={() => onPick(faceAvatar(each.id, colour))}>
            <BotFace avatar={faceAvatar(each.id, colour)} />
          </button>
        ))}
      </div>
      <div className="bt-face-row" role="group" aria-label="Color">
        {FACE_COLOURS.map((each) => (
          <button key={each.id} type="button" className="bt-face-colour" aria-label={each.name} title={each.name}
            aria-pressed={colour === each.id} style={{ '--face-colour': each.color }}
            onClick={() => onPick(faceAvatar(face.id, each.id))} />
        ))}
      </div>
    </div>
  )
}
