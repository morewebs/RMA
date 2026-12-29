import { Fragment, useEffect, useRef, useState } from 'react'

/** A command to run elsewhere, in full, with its Copy. `bare` where the button beside it copies. */
export default function CommandText({ command, label = 'Command', bare = false }) {
  const [state, setState] = useState('idle')
  const box = useRef(null)
  useEffect(() => {
    if (state !== 'copied') return undefined
    const timer = setTimeout(() => setState('idle'), 2500)
    return () => clearTimeout(timer)
  }, [state])
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(command)
      setState('copied')
    } catch {
      // The text is selected instead, so the keyboard can copy it.
      const range = document.createRange()
      range.selectNodeContents(box.current)
      getSelection()?.removeAllRanges()
      getSelection()?.addRange(range)
      setState('failed')
    }
  }
  return (
    <div className="mc-command">
      {/* A line ends between words, never inside a flag. */}
      <code ref={box} aria-label={label}>{command.split(' ').map((word, i) => <Fragment key={i}>{i > 0 && ' '}<span>{word}</span></Fragment>)}</code>
      {!bare && <>
        <button type="button" className="mc-do" onClick={copy}>{state === 'copied' ? 'Copied' : 'Copy'}</button>
        <span className="mc-sr" role="status">{state === 'copied' ? 'Command copied' : state === 'failed' ? 'Could not copy. The command is selected.' : ''}</span>
      </>}
    </div>
  )
}
