// The desktop shell's startup switches for the preview, served in place of
// src/features/machines/this-computer.js.
import { useCallback, useState } from 'react'

const KEY = 'mock-kept'
export const canKeep = !new URLSearchParams(location.search).has('mobile') && !location.pathname.startsWith('/web')
export const readKept = async () => localStorage.getItem(KEY) === '1'
export async function setKept(on) {
  localStorage.setItem(KEY, on ? '1' : '0')
  return on
}
export function useKept() {
  const [kept, set] = useState(() => (canKeep ? localStorage.getItem(KEY) === '1' : null))
  return [kept, useCallback(async (on) => { set(await setKept(on)); return on }, [])]
}
