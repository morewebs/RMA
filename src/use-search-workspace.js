import { useEffect, useState } from 'react'
import { loadBoardState } from './board.js'
import { createBotsClient, loadLocalBotsState } from './bots.js'
import { createSkillsClient, loadLocalSkills } from './skills.js'

const EMPTY = {}

// Only while Search is open. Start with the local views' own fallbacks, then
// update independently if their existing read-only daemon catalogs answer.
export function useSearchWorkspace(enabled, api) {
  const [catalog, setCatalog] = useState(EMPTY)
  useEffect(() => {
    if (!enabled) {
      setCatalog(EMPTY)
      return
    }
    let live = true
    setCatalog({
      tasks: loadBoardState().backlog,
      bots: loadLocalBotsState().bots,
      skills: loadLocalSkills(),
    })
    if (api?.ready) {
      createBotsClient({ api }).list().then(({ workspace }) => {
        if (live) setCatalog((current) => ({ ...current, bots: workspace.bots }))
      }).catch(() => {})
      createSkillsClient({ api }).list().then(({ skills }) => {
        if (live) setCatalog((current) => ({ ...current, skills }))
      }).catch(() => {})
    }
    return () => { live = false }
  }, [enabled, api])
  return catalog
}
