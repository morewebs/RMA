import { useCallback } from 'react'
import { accountUsage } from './app-usage.js'
import { useAppUsage } from './UsageDetails.jsx'
import { accountRoom } from './chat-limit.js'

/// What is left of the plan limits on one computer, for the rows of a menu.
/// Asked for while `enabled`, so while a menu that shows it is open.
export function useAppRoom(apiFor, target, enabled) {
  const { accounts, now } = useAppUsage(apiFor, target, { enabled })
  return useCallback((app, accountId = null) => accountRoom(accountUsage(accounts, app, accountId), now), [accounts, now])
}

/// The quiet words at the end of a menu row.
export const renderRoom = (item) => (item.room ? <span className="nc-item-room">{item.room}</span> : null)
