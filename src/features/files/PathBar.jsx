// The way to where you are: every part can be pressed, dropped on, or typed over.

import { Fragment, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { CaretRight } from '@phosphor-icons/react'
import { crumbsOf } from './paths.js'

export default function PathBar({ path, file = null, bases, parents = false, typing, onTyping, onGo, onTyped, dropOn, dropping }) {
  const all = crumbsOf(path, bases)
  // A heading can name the folder itself: then only the way to it is left.
  const crumbs = parents ? all.slice(0, -1) : all
  const scroll = useRef(null)
  const field = useRef(null)
  const [text, setText] = useState('')
  // The end of a long path is the part that matters.
  useLayoutEffect(() => {
    const box = scroll.current
    if (box) box.scrollLeft = box.scrollWidth
  }, [path, file, typing])
  useEffect(() => {
    if (!typing) return
    setText(file ? `${path}${path.includes('\\') ? '\\' : '/'}${file}` : path)
    requestAnimationFrame(() => field.current?.select())
  }, [typing, path, file])

  if (typing) {
    return (
      <form className="fm-type" onSubmit={(event) => { event.preventDefault(); onTyped(text) }}>
        <input ref={field} autoFocus aria-label="Path" dir="ltr" spellCheck={false} autoCapitalize="none" autoComplete="off" value={text}
          onChange={(event) => setText(event.target.value)} onBlur={() => onTyping(false)}
          onKeyDown={(event) => {
            if (event.key !== 'Escape') return
            event.preventDefault()
            event.stopPropagation()
            onTyping(false)
          }} />
      </form>
    )
  }
  return (
    <nav className="fm-path" aria-label="Folder">
      <div className="fm-crumbs" ref={scroll} dir="ltr">
        {crumbs.map((crumb, i) => {
          const here = i === crumbs.length - 1 && !file && !parents
          return (
            <Fragment key={crumb.path}>
              {i > 0 && <CaretRight className="fm-crumb-gap" size={10} aria-hidden="true" />}
              <button type="button" className="fm-crumb pv" aria-current={here ? 'location' : undefined} title={crumb.path} data-drop={(!here && dropping === crumb.path) || undefined}
                {...(here ? {} : dropOn?.(crumb.path))} onClick={() => onGo(crumb.path)}>{crumb.name}</button>
            </Fragment>
          )
        })}
        {file && <><CaretRight className="fm-crumb-gap" size={10} aria-hidden="true" /><span className="fm-crumb fm-crumb--file pv" aria-current="location">{file}</span></>}
      </div>
      <button type="button" className="fm-path-rest" tabIndex={-1} aria-hidden="true" title="Type a path" onClick={() => onTyping(true)} />
    </nav>
  )
}
