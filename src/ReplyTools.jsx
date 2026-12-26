import { useEffect, useRef, useState } from 'react'
import { Check, Copy } from '@phosphor-icons/react'
import './reply-tools.css'

const SHOWN = 1600

async function toClipboard(text) {
  if (!navigator.clipboard?.writeText) throw new Error('This window has no clipboard.')
  await navigator.clipboard.writeText(text)
}

/// A reply with its own copy button, which gives the reply's Markdown. Its
/// place is kept below the words, so it shows without moving anything.
export function Reply({ text = null, children }) {
  return (
    <div className="cv-node cv-reply">
      {children}
      {text && <CopyReply text={text} />}
    </div>
  )
}

export function CopyReply({ text }) {
  const [done, setDone] = useState(null)
  const timer = useRef(null)
  useEffect(() => () => clearTimeout(timer.current), [])
  const copy = async () => {
    const result = await toClipboard(text).then(() => 'Copied', () => 'Could not copy')
    setDone(result)
    clearTimeout(timer.current)
    timer.current = setTimeout(() => setDone(null), SHOWN)
  }
  const label = done ?? 'Copy reply'
  return (
    <button type="button" className="cv-copy" data-done={done ?? undefined} aria-label={label} title={label} onClick={copy}>
      {done === 'Copied' ? <Check size={15} aria-hidden="true" /> : <Copy size={15} aria-hidden="true" />}
      <span className="cv-copy-said" role="status">{done}</span>
    </button>
  )
}

/// Clicks on the copy buttons markdown.js draws beside code. They are not
/// React's, so what they say is written on the button itself.
export async function copyCode(event) {
  const button = event.target.closest?.('[data-copy-code]')
  if (!button) return
  const code = button.parentElement.querySelector('code')
  const said = await toClipboard(code.textContent).then(() => 'Copied', () => 'Could not copy')
  button.dataset.done = said
  button.setAttribute('aria-label', said)
  button.title = said
  clearTimeout(button.reset)
  button.reset = setTimeout(() => {
    delete button.dataset.done
    button.setAttribute('aria-label', 'Copy code')
    button.title = 'Copy code'
  }, SHOWN)
}
