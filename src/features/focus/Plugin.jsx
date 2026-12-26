// The Focus timer as a built-in plugin (docs/plugins/built-in.md). The shell
// keeps the time; this says when a phase gives way, and ends it when the
// plugin is turned off.

import { useEffect } from 'react'
import { notify } from '../notify/notify.js'
import { focusCommands, watchFocus } from './focus-ipc.js'
import { phaseNews } from './focus.js'
import Indicator from './Indicator.jsx'

function Background() {
  useEffect(() => {
    let before = null
    return watchFocus((state) => {
      const news = phaseNews(before, state)
      before = state
      if (news) notify('focus', news)
    })
  }, [])
  return null
}

async function ending() {
  const state = await focusCommands.read()
  if (!state?.phase) return null
  return {
    title: 'End this focus session?',
    body: `The Focus timer is ${state.paused ? 'paused' : 'running'}. Turning it off ends the session. Your work and rest lengths stay.`,
    action: 'End and turn off',
  }
}

// The shell stops the timer and refuses to start one while `enabled` is false.
// The first Start after the plugin is back on sets it again.
async function off() {
  const state = await focusCommands.read()
  if (state?.enabled) await focusCommands.set({ ...state, enabled: false })
}

export default { Background, Indicator, ending, off }
