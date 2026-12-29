import { useSyncExternalStore } from 'react'

/** A store's value, read again whenever it says that it changed. */
export function useStore(store, read) {
  return useSyncExternalStore(store.subscribe, read)
}
