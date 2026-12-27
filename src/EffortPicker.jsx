import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { CaretRight, Lightning } from '@phosphor-icons/react'
import { fitTriggerPicker } from './picker-anchor.js'
import { menuEdge } from './surface-motion.js'
import { effortChoice, effortPanelLabel, nextEffortIndex } from './effort-picker.js'
import { usePhoneLayout } from './phone-layout.js'
import { usePhoneSheet } from './phone/sheet.js'
import { useBack } from './use-back.js'
import './effort-panel.css'

export { effortLabel } from './effort-picker.js'

const THUMB_RADIUS = 13

export function EffortLabel({ text }) {
  return <span className="effort-chip-label" title={text}>{text}</span>
}

function useEffortAnchor(panelRef, initialButton) {
  useLayoutEffect(() => {
    const panel = panelRef.current
    if (!panel || !initialButton) return
    const viewport = window.visualViewport
    const place = () => {
      const view = {
        width: viewport?.width ?? window.innerWidth,
        height: viewport?.height ?? window.innerHeight,
        offsetLeft: viewport?.offsetLeft ?? 0,
        offsetTop: viewport?.offsetTop ?? 0,
      }
      const trigger = initialButton.getBoundingClientRect()
      const position = fitTriggerPicker(trigger, {
        width: Math.min(panel.offsetWidth, Math.max(0, view.width - 16)),
        height: panel.scrollHeight + panel.offsetHeight - panel.clientHeight,
      }, view, { align: 'center' })
      if (!position) return
      Object.assign(panel.style, {
        left: `${position.left}px`,
        top: `${position.visualTop}px`,
        maxWidth: `${Math.max(0, view.width - 16)}px`,
        maxHeight: `${position.maxHeight}px`,
      })
      menuEdge(panel, trigger)
    }
    const track = new ResizeObserver(place)
    track.observe(initialButton)
    track.observe(panel)
    window.addEventListener('resize', place)
    viewport?.addEventListener('resize', place)
    viewport?.addEventListener('scroll', place)
    const followScroll = ({ target }) => {
      if (target !== panel) place()
    }
    document.addEventListener('scroll', followScroll, true)
    place()
    return () => {
      track.disconnect()
      window.removeEventListener('resize', place)
      viewport?.removeEventListener('resize', place)
      viewport?.removeEventListener('scroll', place)
      document.removeEventListener('scroll', followScroll, true)
    }
  }, [panelRef, initialButton])
}

/// The stepped slider alone, also a row of the / menu. `onPreview` hears the
/// stop under a pointer that is still down. `quiet` leaves the keyboard to the
/// message.
export function EffortTrack({ tiers, value, onEffort, onPreview, rangeRef = null, quiet = false }) {
  // -1 while the chat leaves effort to the App: no stop is chosen, so the
  // panel says so instead of naming the first tier.
  const chosen = tiers.indexOf(value)
  const maximum = Math.max(0, tiers.length - 1)
  const [preview, setShown] = useState(chosen)
  const current = preview < 0 ? -1 : Math.min(preview, maximum)
  const unset = current < 0
  const tier = effortPanelLabel(tiers, current)
  const pointerId = useRef(null)
  const setPreview = (index) => {
    setShown(index)
    onPreview?.(index)
  }

  useEffect(() => {
    if (pointerId.current != null) return
    setShown(chosen)
    onPreview?.(chosen)
  }, [chosen, onPreview])

  function indexAt(event) {
    const { left, width } = event.currentTarget.getBoundingClientRect()
    const travel = Math.max(width - 2 * THUMB_RADIUS, 1)
    const fraction = Math.max(0, Math.min(1, (event.clientX - left - THUMB_RADIUS) / travel))
    return Math.round(fraction * maximum)
  }

  function commit(index) {
    setPreview(index)
    const next = effortChoice(tiers, index, chosen)
    if (next != null) onEffort(next)
  }

  function finishPointer(event, cancelled = false) {
    if (pointerId.current !== event.pointerId) return
    pointerId.current = null
    if (cancelled) setPreview(chosen)
    else commit(indexAt(event))
  }

  return (
    <div className="effort-panel-slider" data-unset={unset || undefined} style={{
      '--effort-position': maximum && !unset ? current / maximum : 0,
      '--effort-thumb-size': `${THUMB_RADIUS * 2}px`,
    }}>
      <span className="effort-panel-track" aria-hidden="true" />
      <span className="effort-panel-fill" aria-hidden="true" />
      {tiers.map((level, index) => (
        <span key={level} className="effort-panel-stop" aria-hidden="true"
          data-passed={index < current || undefined} style={{ '--effort-position': maximum ? index / maximum : 0 }} />
      ))}
      <span className="effort-panel-thumb" aria-hidden="true" />
      <input
        className="effort-panel-range"
        type="range"
        step={1}
        min={0}
        max={maximum}
        value={unset ? 0 : current}
        ref={rangeRef}
        tabIndex={quiet ? -1 : undefined}
        aria-label="Reasoning effort"
        aria-valuetext={tier}
        onPointerDown={(event) => {
          if (!event.isPrimary || event.button !== 0) return
          // Keep the input's native focus and semantics, but commit after
          // release instead of letting Chromium commit a track press early.
          event.preventDefault()
          pointerId.current = event.pointerId
          if (!quiet) event.currentTarget.focus({ preventScroll: true })
          event.currentTarget.setPointerCapture(event.pointerId)
          setPreview(indexAt(event))
        }}
        onPointerMove={(event) => {
          if (pointerId.current === event.pointerId) setPreview(indexAt(event))
        }}
        onPointerUp={(event) => finishPointer(event)}
        onPointerCancel={(event) => finishPointer(event, true)}
        onLostPointerCapture={(event) => finishPointer(event, true)}
        onChange={({ currentTarget }) => {
          if (pointerId.current == null) commit(currentTarget.valueAsNumber)
        }}
        onKeyDown={(event) => {
          const next = nextEffortIndex(current, event.key, tiers.length)
          if (next == null) return
          event.preventDefault()
          event.stopPropagation()
          if (next !== current) commit(next)
        }}
      />
    </div>
  )
}

export function EffortSlider({
  tiers, value, modelLabel, opener, fast, fastSupported, leaving,
  onEffort, onFast, onPickModel, onClose,
}) {
  const phone = usePhoneLayout()
  const panelRef = useRef(null)
  const rangeRef = useRef(null)
  const [button] = useState(opener)
  const [preview, setPreview] = useState(() => tiers.indexOf(value))
  const tier = effortPanelLabel(tiers, preview)
  const showClose = useRef(onClose)
  showClose.current = onClose
  useBack(true, () => showClose.current?.())
  useEffortAnchor(panelRef, phone ? null : button)
  usePhoneSheet(panelRef, onClose, phone, leaving)

  useEffect(() => {
    rangeRef.current?.focus({ preventScroll: true })
  }, [])

  useEffect(() => {
    const handleEscape = (event) => {
      if (event.key !== 'Escape' || !showClose.current) return
      event.stopPropagation()
      showClose.current()
      button?.focus?.({ preventScroll: true })
    }
    const outside = ({ target }) => {
      // The sheet's own dim page closes it on the finished tap.
      if (target.closest?.('.phs-scrim')) return
      if (panelRef.current?.contains(target) || button?.closest('.nc-effort-wrap')?.contains(target)) return
      if (button?.contains(target)) return
      showClose.current?.()
    }
    document.addEventListener('keydown', handleEscape, true)
    window.addEventListener('mousedown', outside)
    return () => {
      document.removeEventListener('keydown', handleEscape, true)
      window.removeEventListener('mousedown', outside)
    }
  }, [button])

  return createPortal(
    <div
      className={`nc-effort effort-panel${phone ? ' effort-panel--phone' : ''}`}
      ref={panelRef}
      data-closing={leaving || undefined}
      role="group"
      aria-label="Effort"
    >
      <div className="effort-panel-summary">
        <strong aria-live="off">{tier}</strong>
        {modelLabel && (onPickModel ? (
          <button type="button" className="effort-panel-model" onClick={onPickModel} title="Switch model">
            <span>{modelLabel}</span>
            <CaretRight size={12} aria-hidden="true" />
          </button>
        ) : (
          <span className="effort-panel-caption">{modelLabel}</span>
        ))}
        {fastSupported && (
          <button type="button" className="effort-panel-fast" onClick={onFast} aria-pressed={fast}
            aria-label={fast ? 'Fast mode on' : 'Fast mode off'}>
            <Lightning weight={fast ? 'fill' : 'regular'} size={16} aria-hidden="true" />
          </button>
        )}
      </div>
      <EffortTrack tiers={tiers} value={value} onEffort={onEffort} onPreview={setPreview} rangeRef={rangeRef} />
    </div>,
    document.body,
  )
}
