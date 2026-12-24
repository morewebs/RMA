import { appTag } from './harness-names.js'
import './beta-tag.css'

// The small word beside an App whose support is still being finished. Drawn
// where Apps are chosen, installed and managed; never part of the name itself.
export default function BetaTag({ app }) {
  const tag = appTag(app)
  return tag ? <span className="app-tag">{tag}</span> : null
}
