import { useEffect, useEffectEvent, useRef, useState } from 'react'
import { ArrowClockwise, Check, CornersOut, DownloadSimple, Minus, Plus, WarningCircle } from '@phosphor-icons/react'
import { saveHere } from './features/files/save-here.js'
import { fitPicture, MAX_ZOOM, movePicture, pictureName, pinchPicture } from './picture-view.js'
import './picture-preview.css'

function point(stage, event) {
  const rect = stage.getBoundingClientRect()
  return { x: event.clientX - rect.left - rect.width / 2, y: event.clientY - rect.top - rect.height / 2 }
}

function Tool({ label, shortcut, disabled = false, onClick, children, className }) {
  return (
    <button type="button" className={className} aria-label={label} title={shortcut ? `${label} (${shortcut})` : label}
      aria-disabled={disabled} onClick={disabled ? undefined : onClick}>
      {children}
    </button>
  )
}

function Download({ original, name }) {
  const [state, setState] = useState('ready')
  const filename = pictureName(name, original.type)
  useEffect(() => {
    if (state !== 'saved') return
    const timer = setTimeout(() => setState('ready'), 2000)
    return () => clearTimeout(timer)
  }, [state])
  if (!filename) return null
  const save = async () => {
    if (state === 'saving') return
    setState('saving')
    try {
      await saveHere(filename, original)
      setState('saved')
    } catch {
      setState('failed')
    }
  }
  const Icon = state === 'saved' ? Check : state === 'failed' ? WarningCircle : DownloadSimple
  const label = { ready: 'Download original', saving: 'Saving picture', saved: 'Picture saved', failed: 'Could not save picture. Try again' }[state]
  return <Tool label={label} disabled={state === 'saving'} onClick={save}><Icon size={18} /></Tool>
}

function PictureTools({ view, zoomTo, rotate, original, name }) {
  const { width, height, zoom, fit } = view
  const percent = `${Math.round(zoom * 100)}%`
  return (
    <div className="picture-tools" role="group" aria-label="Picture tools">
      <span className="picture-dimensions">{width} × {height}</span>
      <Tool label="Zoom out" shortcut="-" disabled={zoom === fit} onClick={() => zoomTo(zoom / 1.25)}><Minus size={18} /></Tool>
      <Tool label={`Zoom ${percent}. Actual size`} className="picture-scale" shortcut="1" onClick={() => zoomTo(1)}>{percent}</Tool>
      <Tool label="Zoom in" shortcut="+" disabled={zoom === MAX_ZOOM} onClick={() => zoomTo(zoom * 1.25)}><Plus size={18} /></Tool>
      <Tool label="Fit to window" shortcut="0" disabled={zoom === fit} onClick={() => zoomTo(fit)}><CornersOut size={18} /></Tool>
      <Tool label="Rotate clockwise" shortcut="R" onClick={rotate}><ArrowClockwise size={18} /></Tool>
      {original && <Download original={original} name={name} />}
    </div>
  )
}

export default function PicturePreview({ src, alt, onError, original, name }) {
  const stage = useRef(null)
  const picture = useRef(null)
  const pointers = useRef(new Map())
  const dragged = useRef(false)
  const [view, setView] = useState(null)
  const [animate, setAnimate] = useState(false)
  const [broken, setBroken] = useState(false)

  function measure(rotate = false) {
    const { naturalWidth, naturalHeight } = picture.current
    const { clientWidth, clientHeight } = stage.current
    setAnimate(rotate)
    setView((old) => {
      const turns = (old?.turns ?? 0) + Number(rotate)
      const fit = fitPicture(naturalWidth, naturalHeight, clientWidth, clientHeight, turns)
      if (!fit || rotate || !old || old.zoom === old.fit) return fit
      return movePicture({ ...fit, x: old.x, y: old.y, zoom: old.zoom }, old.zoom)
    })
  }

  function zoomTo(zoom, at) {
    setAnimate(true)
    setView((old) => movePicture(old, zoom, at))
  }

  const wheel = useEffectEvent((event) => {
    event.preventDefault()
    if (!view || !event.deltaY) return
    const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? stage.current.clientHeight : 1
    const delta = event.deltaY * unit * (event.ctrlKey ? 0.01 : 0.002)
    const factor = Math.exp(-Math.max(-0.5, Math.min(0.5, delta)))
    const at = point(stage.current, event)
    setAnimate(false)
    setView((old) => movePicture(old, old.zoom * factor, at))
  })

  const keyDown = useEffectEvent((event) => {
    if (!view || event.ctrlKey || event.metaKey || event.altKey || event.defaultPrevented) return
    // Plain Left and Right belong to the gallery.
    if (event.shiftKey && event.key.startsWith('Arrow') && view.zoom > view.fit) {
      const x = event.key === 'ArrowLeft' ? 64 : event.key === 'ArrowRight' ? -64 : 0
      const y = event.key === 'ArrowUp' ? 64 : event.key === 'ArrowDown' ? -64 : 0
      setAnimate(true)
      setView(movePicture(view, view.zoom, { x: 0, y: 0 }, { x, y }))
      event.preventDefault()
      event.stopPropagation()
      return
    }
    switch (event.key.toLowerCase()) {
      case '+': case '=': zoomTo(view.zoom * 1.25); break
      case '-': zoomTo(view.zoom / 1.25); break
      case '0': zoomTo(view.fit); break
      case '1': zoomTo(1); break
      case 'r': measure(true); break
      default: return
    }
    event.preventDefault()
    event.stopPropagation()
  })

  useEffect(() => {
    const box = stage.current
    // The gallery arrows and close button live outside the picture.
    const host = box.closest('[role="dialog"], [data-picture-keys]') ?? box
    const observer = new ResizeObserver(() => measure())
    observer.observe(box)
    box.addEventListener('wheel', wheel, { passive: false })
    host.addEventListener('keydown', keyDown)
    return () => {
      observer.disconnect()
      box.removeEventListener('wheel', wheel)
      host.removeEventListener('keydown', keyDown)
    }
  }, [])

  function down(event) {
    if (!view || event.button !== 0 || pointers.current.size >= 2) return
    dragged.current = pointers.current.size > 0
    pointers.current.set(event.pointerId, point(stage.current, event))
    event.target.setPointerCapture(event.pointerId)
  }

  function move(event) {
    const points = pointers.current
    const from = points.get(event.pointerId)
    if (!from || !view) return
    const to = point(stage.current, event)
    if (!dragged.current && Math.hypot(to.x - from.x, to.y - from.y) < 4) return
    dragged.current = true
    const other = [...points.values()].find((p) => p !== from)
    points.set(event.pointerId, to)
    if (!other && view.zoom === view.fit) return
    setAnimate(false)
    setView((old) => other ? pinchPicture(old, other, from, to) : movePicture(old, old.zoom, from, to))
  }

  function up(event) {
    pointers.current.delete(event.pointerId)
  }

  const fitted = view?.zoom === view?.fit
  function click(event) {
    if (dragged.current) {
      event.stopPropagation()
      return
    }
    if (!view || event.target !== picture.current || event.detail > 1) return
    zoomTo(fitted ? Math.max(1, view.fit * 2) : view.fit, point(stage.current, event))
  }

  return (
    <div className="picture-view">
      <div className="picture-stage" ref={stage} data-pinch="" data-swipe-ignore={fitted ? undefined : ''}
        onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={up} onLostPointerCapture={up} onClick={click}>
        <img className="pv" ref={picture} src={src} alt={alt} draggable={false}
          onLoad={() => measure()} onError={onError ?? (() => setBroken(true))}
          data-animate={animate ? '' : undefined}
          style={view ? {
            transform: `translate(-50%, -50%) translate(${view.x}px, ${view.y}px) rotate(${view.turns * 90}deg) scale(${view.zoom})`,
          } : { visibility: 'hidden' }} />
        {broken && <span role="alert">Picture unavailable</span>}
      </div>
      {view && <PictureTools view={view} zoomTo={zoomTo} rotate={() => measure(true)} original={original} name={name} />}
    </div>
  )
}
