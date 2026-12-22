import { useSyncExternalStore } from 'react'
import { companionPrefs, subscribePrefs } from './prefs.js'

export const useCompanionPrefs = () => useSyncExternalStore(subscribePrefs, companionPrefs, companionPrefs)
