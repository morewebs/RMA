import { useEffect, useSyncExternalStore } from 'react'
import { revealStore } from './reveal.js'

const useAsked = () => useSyncExternalStore(revealStore.subscribe, revealStore.read, revealStore.read)

/** A fold around the asked step: opens so the step's card can show. */
export function useReveal(holds, setOpen) {
  const asked = useAsked()
  useEffect(() => {
    if (asked?.open && holds(asked.id)) setOpen(true)
  }, [asked]) // eslint-disable-line react-hooks/exhaustive-deps
}

/** The card itself: does what was asked, once. `onOpened` follows an opening. */
export function useRevealCard(stepId, open, setOpen, onOpened) {
  const asked = useAsked()
  useEffect(() => {
    if (!asked || !stepId || asked.id !== stepId) return
    setOpen(asked.open)
    if (asked.open) onOpened()
    revealStore.done(asked)
  }, [asked]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => (open && stepId ? revealStore.shown(stepId) : undefined), [open, stepId])
}
