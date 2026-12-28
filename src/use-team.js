import { useCallback, useEffect, useRef, useState } from 'react'
import { seg } from './shape.js'
import { changeProblem, directoryAnswer, offerCount, signInRefused, teamChoice, teamsProblem } from './cloud-teams.js'

const activeKey = (accountId) => `openremote.teams.active.${accountId}`

function rememberedTeam(accountId) {
  try {
    return localStorage.getItem(activeKey(accountId))
  } catch {
    return null
  }
}

// The directory: your teams, invitations waiting for you, and teams you may
// join. Every answer is tied to the sign-in that asked for it, so an old
// request cannot bring back a list after sign-out or an account change.
// `signIns` is the daemon's count of finished sign-ins: a new one asks again.
export function useTeams(request, accountId, signIns = null) {
  const [state, setState] = useState(null)
  const [revision, setRevision] = useState(0)
  const [active, setActive] = useState(() => accountId ? { accountId, id: rememberedTeam(accountId) } : null)
  const reload = useCallback(() => setRevision((n) => n + 1), [])
  useEffect(() => {
    if (accountId) setActive((current) => current?.accountId === accountId ? current : { accountId, id: rememberedTeam(accountId) })
  }, [accountId])
  useEffect(() => {
    if (!request || !accountId) return
    let active = true
    let call = null
    const refresh = async () => {
      call?.abort()
      const controller = new AbortController()
      call = controller
      try {
        const answer = directoryAnswer(await request('GET', '', null, controller.signal))
        if (active && !controller.signal.aborted) setState({ accountId, ...answer })
      } catch (error) {
        if (active && !controller.signal.aborted) setState({ accountId, signIns, error: teamsProblem(error, true), signInEnded: signInRefused(error) })
      }
    }
    // Coming back to the window is when a new invitation is most likely to
    // matter, so it asks again then, not only on the slow beat.
    const onVisible = () => { if (document.visibilityState === 'visible') refresh() }
    refresh()
    const timer = setInterval(refresh, 30000)
    document.addEventListener('visibilitychange', onVisible)
    return () => {
      active = false
      call?.abort()
      clearInterval(timer)
      document.removeEventListener('visibilitychange', onVisible)
    }
  }, [request, accountId, revision, signIns])
  // A refusal from before the latest sign-in is out of date.
  const outdated = state?.signInEnded && state.signIns !== signIns
  const current = accountId && state?.accountId === accountId && !outdated ? state : null
  const teams = current?.teams ?? []
  // With no account, nothing was remembered: an unloaded account (undefined)
  // must not match a missing choice (null).
  const selected = teamChoice(teams, accountId && active?.accountId === accountId ? active.id : null)
  return {
    request,
    reload,
    state: current,
    teams,
    invites: current?.invites ?? [],
    joinable: current?.joinable ?? [],
    email: current?.email ?? null,
    unverified: current?.unverified === true,
    offers: offerCount(current),
    selected,
    selectTeam: (id) => {
      setActive({ accountId, id })
      try {
        localStorage.setItem(activeKey(accountId), id)
      } catch {
        // The choice still holds for this window.
      }
    },
  }
}

const MAIL_ASKS = 12

// One team's people, settings and App guidance. A refresh keeps the last
// answer on screen until the new one arrives, so nothing blinks.
export function useTeamDetail(request, teamId, stamp) {
  const path = '/' + seg(teamId)
  const [loaded, setLoaded] = useState(null)
  const [failure, setFailure] = useState(null)
  const [version, setVersion] = useState(0)
  useEffect(() => {
    const controller = new AbortController()
    request('GET', path, null, controller.signal).then((result) => {
      if (controller.signal.aborted) return
      if (!Array.isArray(result?.members)) throw new Error('The member list is incomplete.')
      setFailure(null)
      setLoaded({ path, team: result })
    }).catch((reason) => {
      if (controller.signal.aborted) return
      setLoaded((current) => current?.path === path ? null : current)
      setFailure({ path, message: teamsProblem(reason) })
    })
    return () => controller.abort()
  }, [path, request, version, stamp])
  const refresh = useCallback(() => setVersion((n) => n + 1), [])
  // An invitation says "Sending email" until the Cloud knows how it went, so
  // ask again for a while.
  const asks = useRef(0)
  useEffect(() => {
    if (!loaded?.team.invites?.some((row) => row.mail === 'queued')) {
      asks.current = 0
      return undefined
    }
    if (asks.current >= MAIL_ASKS) return undefined
    const timer = setTimeout(() => {
      asks.current += 1
      refresh()
    }, 2500)
    return () => clearTimeout(timer)
  }, [loaded, refresh])
  return {
    path,
    detail: loaded?.path === path ? loaded.team : null,
    problem: failure?.path === path ? failure.message : null,
    refresh,
    retry: () => {
      setFailure(null)
      refresh()
    },
  }
}

// One change at a time per team view. An answer that arrives after the
// person moved to another team does not touch that team's notes.
export function useTeamAction(path, { refresh, reload }) {
  const [pending, setPending] = useState('')
  const [notice, setNotice] = useState(null)
  const busy = useRef(false)
  const live = useRef(path)
  live.current = path
  const [shown, setShown] = useState(path)
  if (shown !== path) {
    setShown(path)
    setNotice(null)
  }
  const run = useCallback(async (key, perform, { at = key, done, leaving = false, problem = changeProblem } = {}) => {
    if (busy.current) return false
    busy.current = true
    const from = live.current
    setPending(key)
    setNotice(null)
    try {
      const result = await perform()
      if (live.current === from) {
        const said = done?.(result)
        // A note may carry more than words, such as new invite codes to copy.
        if (typeof said === 'string') setNotice({ at, text: said })
        else if (typeof said?.text === 'string') setNotice({ ...said, at })
        // After leaving, the directory picks the next team; refreshing this
        // one would only flash a "not available" error.
        if (!leaving) refresh()
      }
      reload()
      return true
    } catch (reason) {
      if (live.current === from) setNotice({ at, text: problem(reason), problem: true })
      return false
    } finally {
      busy.current = false
      setPending('')
    }
  }, [refresh, reload])
  return { pending, notice, setNotice, run }
}
