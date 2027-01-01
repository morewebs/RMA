import { Fragment, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { CaretRight, Check, MagnifyingGlass, X, ArrowLeft } from '@phosphor-icons/react'
import { usePhoneLayout } from './phone-layout.js'
import { useBack } from './use-back.js'
import { fitPicker, fitTriggerPicker, isRealPoint, resolvePickerSpot } from './picker-anchor.js'
import { filterPickerItems, pickerRows, pickerSections } from './picker-filter.js'
import MotionFold from './MotionFold.jsx'
import { menuEdge } from './surface-motion.js'
import './pickermenu.css'
import './toggle.css'
import './beta-tag.css'
import { cursorAfterPick } from './composer-cursor.js'
import { shouldRestoreFocus, useDialog } from './dialog-focus.js'
import { usePhoneSheet } from './phone/sheet.js'

function PickerQuery({ inputRef, value, onInput, hint, label }) {
  return (
    <label className="nc-search">
      <MagnifyingGlass size={14} aria-hidden="true" />
      <input
        ref={inputRef}
        value={value}
        onChange={({ target }) => onInput(target.value)}
        placeholder={hint}
        aria-label={hint || `Search ${label.toLowerCase()}`}
        autoComplete="off"
        spellCheck={false}
      />
    </label>
  )
}

// The typed text inside a row's name, marked while searching. Names that are
// not plain text (a mark, a component) are left as they are.
function markMatch(name, query) {
  const needle = query.trim()
  if (!needle || typeof name !== 'string') return name
  const at = name.toLowerCase().indexOf(needle.toLowerCase())
  if (at < 0) return name
  return (
    <>
      {name.slice(0, at)}
      <span className="nc-match">{name.slice(at, at + needle.length)}</span>
      {name.slice(at + needle.length)}
    </>
  )
}

// A list long enough to scroll when the menu first opens keeps its
// scrollbar's room while the menu is open (see .nc-items in pickermenu.css):
// filtering it shorter must not move the checks and paths sideways.
function markScrolling(menu) {
  if (menu.hasAttribute('data-scrolls')) return
  const list = menu.querySelector('.nc-items')
  if (list && list.scrollHeight > list.clientHeight + 1) menu.setAttribute('data-scrolls', '')
}

/**
 * The dropdown engine shared by the model / harness / device pickers.
 * Opens next to its trigger, searches, groups (optional), keyboard-navigates,
 * clamps to the viewport, scrolls internally.
 *
 * A row may carry the catalog's own two extra facts, both rendered as the
 * harness sent them: `detail`, a muted second line under the name (a model's
 * cost tier), and `note`, the row's hover sentence. `tone: 'danger'` marks a
 * row that removes or ends something.
 *
 * With `collapsible`, `groups` is the list of sections ([{ id, label }]), each
 * row's `group` is a section's id, and a section's header folds it. A row's
 * `subgroup` ({ id, label }) heads the run of rows it starts.
 */
export default function PickerMenu({
  label,
  searchPlaceholder,
  items,
  groups, // [{ label, items }] or null for a flat list; [{ id, label }] with `collapsible`
  collapsible = null, // { state: { [section]: true when folded }, onToggle(section, folded) }
  selectedId,
  onChoose,
  onClose,
  anchor, // { left, top }, for point menus without a button
  opener, // explicit trigger for shortcuts and menus opened from another menu
  portal = false, // escape the phone sheet, except when a dialog owns the menu
  renderIcon,
  renderTrailing,
  renderBeside, // more buttons at the end of an item's row, each its own action
  empty, // the line when nothing matches, in place of the one made from the label
  renderSubline, // a muted second line inside the item (efforts, paths)
  wide, // room for sublines without cramped trailing text
  compact = false, // tighter row density and width (e.g. model selector)
  className, // surface-specific styling without a separate dropdown engine
  controls, // settings of the chosen row, pinned under the list; the menu is then a dialog that holds a list
  footer, // a pinned action row under the list; renders in the empty state too
  note, // one line under the search field, for a list the caller knows is stale
  hideSearch,
  leaving,
  align = 'left',
  place = 'below', // the side of the trigger it opens on when there is room
  presentation = 'picker',
  onBack = null,
}) {
  const phone = usePhoneLayout()
  const actions = presentation === 'actions'
  const [query, setQuery] = useState('')
  const [cursor, setCursor] = useState(0)
  const panelRef = useRef(null)
  const ref = panelRef
  const searchRef = useRef(null)
  // The element that opened this menu, kept for two uses: its rect places a menu opened
  // from the keyboard, and it takes the keyboard back when the menu closes. Both are
  // knowable only during the first render, while the trigger still holds focus, which
  // is why the ref is filled from the state initialiser rather than an effect.
  const triggerRef = useRef(null)
  const openerRef = useRef(null)
  // Set once a row was picked, and once the keyboard has been handed on.
  const pickedRef = useRef(false)
  const handedOn = useRef(false)
  // Capture the opener before focus moves into the menu, but measure it live
  // so resizing and scrolling do not separate the menu from its button.
  const [spot] = useState(() => {
    const active = typeof document === 'undefined' ? null : document.activeElement
    triggerRef.current = active && active !== document.body ? active : null
    const button = active?.closest?.('[aria-haspopup="listbox"], [data-picker]')
    const rect = button?.getBoundingClientRect()
    const opensHere = rect && (!isRealPoint(anchor) || button.getAttribute('aria-expanded') === 'true' ||
      (anchor.left >= rect.left && anchor.left <= rect.right && anchor.top >= rect.top && anchor.top <= rect.bottom))
    openerRef.current = opener ?? (opensHere ? button : null)
    return resolvePickerSpot(anchor, triggerRef.current?.getBoundingClientRect?.() ?? null)
  })

  const filtered = filterPickerItems(items, query)

  useBack(true, onClose)
  // Before the dialog's own effects, so the page around it is already there.
  usePhoneSheet(panelRef, onClose, phone, leaving)
  useDialog(panelRef, onClose, { open: actions && phone, esc: false })

  // A pick for a message goes on in its box, where the next words belong.
  // Escape gives the keyboard back to the button. A click into another
  // field during the fade owns the caret, even after this menu unmounts.
  const handOn = () => {
    if (handedOn.current || !shouldRestoreFocus(panelRef.current)) return
    handedOn.current = true
    const from = triggerRef.current ?? openerRef.current
    if (pickedRef.current && !phone && !actions && cursorAfterPick(openerRef.current ?? from)) return
    if (from?.isConnected) from.focus?.({ preventScroll: true })
  }
  const handOnRef = useRef(handOn)
  handOnRef.current = handOn
  const choose = (id) => {
    pickedRef.current = true
    onChoose(id)
  }
  // It fades for a moment after a pick, and keys are typed in that moment.
  useLayoutEffect(() => { if (leaving && pickedRef.current) handOnRef.current() }, [leaving])

  // The newest onClose, without starting the effect below again: a chat that is
  // replying renders all the time, and each run would pull the focus back to
  // the search field.
  const closeRef = useRef(onClose)
  useEffect(() => { closeRef.current = onClose })
  useEffect(() => {
    handedOn.current = false
    // On a phone the keyboard would cover the list it's searching; the
    // search field is a tap away.
    const focusTarget = phone ? panelRef.current : searchRef.current ?? panelRef.current
    focusTarget?.focus({ preventScroll: true })
    // The trigger is what held focus when this menu opened (see the comment above):
    // without this, closing the menu left focus on the document body, so a person who
    // chose with Enter had lost their place in the page.
    const close = (e) => {
      if (ref.current && ref.current.contains(e.target)) return
      // The phone sheet's own dim page closes it on the finished tap.
      if (e.target.closest?.('.phs-scrim')) return
      // A press on a picker trigger belongs to that trigger's toggle handler.
      if (openerRef.current?.contains(e.target) || e.target.closest?.('[data-picker]')) return
      // In the capture phase, because React delegates its handlers at the root: a
      // dialog's backdrop close ran before a bubble-phase window listener in the same
      // press, so clicking the backdrop to dismiss this menu also closed the dialog
      // that hosted it. Only swallow the backdrop press, not an interaction
      // with the next control.
      if (e.target.matches?.('.dv-modal-backdrop, .si-backdrop, .kb-backdrop, .vp-backdrop, .ab-backdrop')) e.stopPropagation()
      closeRef.current()
    }
    window.addEventListener('mousedown', close, true)
    return () => {
      window.removeEventListener('mousedown', close, true)
      handOnRef.current()
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  // An action menu shows its next list in the same panel: it starts unsearched
  // and with the keyboard, which the row that opened it took along.
  const shownLabel = useRef(label)
  useLayoutEffect(() => {
    if (!actions || shownLabel.current === label) return
    shownLabel.current = label
    setQuery('')
    setCursor(0)
    ;(phone ? panelRef.current : searchRef.current ?? panelRef.current)?.focus({ preventScroll: true })
  }, [actions, label, phone])

  useEffect(() => {
    // With nothing selected a folding list starts on its first row, not on
    // the header above it: Enter should pick, as it does in every other list.
    const at = rows.findIndex((row) => !row.section && (row.checked ?? row.id === selectedId))
    setCursor(Math.max(0, at >= 0 ? at : rows.findIndex((row) => !row.section)))
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [query])

  useLayoutEffect(() => {
    if (!ref.current || phone) return undefined
    const el = ref.current
    const keepInView = () => {
      if (!el.isConnected) return
      const visual = window.visualViewport
      const viewport = {
        width: visual?.width ?? window.innerWidth,
        height: visual?.height ?? window.innerHeight,
        offsetTop: visual?.offsetTop ?? 0,
        offsetLeft: visual?.offsetLeft ?? 0,
      }
      const extra = el.querySelector(':scope > .nc-controls')?.offsetHeight ?? 0
      const heightLimit = Math.max(0, Math.min((actions ? 620 : compact ? 280 : 380) + extra, viewport.height - 16))
      el.style.maxHeight = `${heightLimit}px`
      markScrolling(el)
      el.style.maxWidth = `${Math.max(0, viewport.width - 16)}px`
      const size = el.getBoundingClientRect()
      const rect = openerRef.current?.getBoundingClientRect()
      const anchored = fitTriggerPicker(rect, size, viewport, { prefer: place, align })
      const position = anchored ?? fitPicker(spot, size, viewport, place)
      if (anchored) {
        el.style.maxHeight = `${Math.min(heightLimit, anchored.maxHeight)}px`
        markScrolling(el)
      }
      el.style.left = `${position.left}px`
      const unanchoredTop = place === 'above'
        ? position.top - Math.min(size.height, position.maxHeight) - 8
        : position.top
      el.style.top = `${anchored?.visualTop ?? unanchoredTop}px`
      menuEdge(el, rect, spot.top)
    }
    keepInView()
    // Fonts and async rows can change the height after the first layout.
    const observer = new ResizeObserver(keepInView)
    observer.observe(el)
    const trigger = openerRef.current
    if (trigger) observer.observe(trigger)
    const onScroll = (event) => {
      if (!el.contains(event.target)) keepInView()
    }
    if (trigger) document.addEventListener('scroll', onScroll, true)
    window.addEventListener('resize', keepInView)
    window.visualViewport?.addEventListener('resize', keepInView)
    window.visualViewport?.addEventListener('scroll', keepInView)
    return () => {
      observer.disconnect()
      document.removeEventListener('scroll', onScroll, true)
      window.removeEventListener('resize', keepInView)
      window.visualViewport?.removeEventListener('resize', keepInView)
      window.visualViewport?.removeEventListener('scroll', keepInView)
    }
  })

  useEffect(() => {
    ref.current?.querySelector('.nc-item.cursor, .nc-section.cursor')?.scrollIntoView({ block: 'nearest' })
  }, [cursor])

  // Keys are handled at the menu root, not on the search input: Tab can
  // move focus to the footer row, and Escape / arrows / Enter keep
  // working from wherever focus sits inside the menu. Enter on a
  // focused footer button is its own native click - the item Enter
  // here only fires when the input still holds focus.
  const onKeyDown = (e) => {
    if (e.key === 'Escape') {
      e.stopPropagation()
      if (onBack) onBack()
      else onClose()
      return
    }
    if (e.target.closest?.('.nc-controls')) return
    if (e.key === 'Enter' && e.target.closest?.('.nc-footer')) return
    const typingInQuery = searchRef.current === e.target
    // Left and Right fold and unfold the section the cursor is in. In a
    // search they belong to the text caret, and nothing is folded.
    if (sections && !searching && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) {
      const id = e.target.dataset?.section ?? rows[cursor]?.section ?? rows[cursor]?.group
      const section = sections.find((entry) => entry.id === id)
      if (!section) return
      e.preventDefault()
      if (section.open === (e.key === 'ArrowLeft')) toggleSection(section)
      return
    }
    if (!(hideSearch || typingInQuery || (actions && e.target.closest?.('.nc-item')))) return
    if (actions && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) {
      e.preventDefault()
      const rows = [...ref.current.querySelectorAll('.nc-item')]
      const at = rows.indexOf(document.activeElement)
      const step = e.key === 'ArrowDown' ? 1 : -1
      let next = at < 0 ? (step > 0 ? 0 : rows.length - 1) : at
      for (let n = 0; n < rows.length; n++) {
        if (at >= 0 || n > 0) next = (next + step + rows.length) % rows.length
        if (!rows[next].disabled) break
      }
      setCursor(next)
      rows[next]?.focus()
      return
    }
    if (actions && e.target.tagName === 'BUTTON' && e.key === 'Enter') return
    // Home and End jump to the ends of the list, unless the search field
    // has the keyboard: there they move the text caret, as in any field.
    if ((e.key === 'Home' || e.key === 'End') && !typingInQuery) {
      // In the order the rows are drawn, which groups can differ from the list's.
      const enabled = rows.flatMap((row, i) => (row.disabled ? [] : [i]))
      if (!enabled.length) return
      e.preventDefault()
      const next = e.key === 'Home' ? enabled[0] : enabled[enabled.length - 1]
      setCursor(next)
      if (actions) ref.current.querySelectorAll('.nc-item')[next]?.focus()
      return
    }
    if (e.key === 'ArrowDown') {
      e.preventDefault()
      setCursor((c) => Math.min(rows.length - 1, c + 1))
    } else if (e.key === 'ArrowUp') {
      e.preventDefault()
      setCursor((c) => Math.max(0, c - 1))
    } else if (e.key === 'Enter') {
      e.preventDefault()
      const item = rows[cursor]
      if (item?.section) toggleSection(sections.find((entry) => entry.id === item.section))
      else if (item && !item.disabled) choose(item.id)
    }
  }

  const searching = query.trim() !== ''
  const sections = collapsible && groups
    ? pickerSections(filtered, groups, { collapsed: collapsible.state, searching })
    : null
  const grouped = sections ?? (groups
    ? (() => {
        const byLabel = new Map()
        for (const item of filtered) {
          const g = item.group ?? ''
          if (!byLabel.has(g)) byLabel.set(g, [])
          byLabel.get(g).push(item)
        }
        return [...byLabel.entries()].map(([label, items]) => ({ label, items }))
      })()
    : [{ label: null, items: filtered }])
  // Every row the cursor can stand on, in the order they are drawn.
  const rows = sections ? pickerRows(sections, { searching }) : grouped.flatMap((group) => group.items)
  const toggleSection = (section) => {
    // The rows above a header do not change with it, so its place holds.
    setCursor(rows.findIndex((row) => row.section === section.id))
    collapsible.onToggle(section.id, section.open)
  }

  let flatIndex = -1

  // The empty state reads differently by cause: a search that found
  // nothing names the query; a list with nothing in it yet says so
  // plainly ("no harnesses yet" is the moment the footer row carries
  // the action). A label ending in a consonant and a y takes "ies".
  const plural = (word) => {
    const lower = word.toLowerCase()
    if (lower.endsWith('s')) return `${lower}es`
    if (/[^aeiou]y$/.test(lower)) return `${lower.slice(0, -1)}ies`
    return `${lower}s`
  }
  const emptyLine = empty ?? (query.trim()
    ? `No ${plural(label)} match "${query}"`
    : `No ${plural(label)} yet`)

  const mixed = items?.some((item) => item.toggle)
  const renderItem = (item) => {
    flatIndex++
    const i = flatIndex
    const selected = item.checked ?? item.id === selectedId
    const beside = renderBeside?.(item)
    const row = (
      <button
        key={item.id}
        className={`nc-item${item.detail ? ' has-detail' : ''}${item.tone === 'danger' ? ' is-danger' : ''}${
          selected ? ' selected' : ''
        }${item.toggle ? ' nc-item-toggle' : ''}${i === cursor ? ' cursor' : ''}`}
        role={actions ? 'menuitem' : item.toggle ? 'switch' : mixed ? 'radio' : 'option'}
        aria-checked={mixed ? selected : undefined}
        aria-selected={actions || mixed ? undefined : selected}
        disabled={item.disabled || undefined}
        title={item.note || undefined}
        onClick={() => choose(item.id)}
        // On movement, not on entry: when the arrow keys scroll the
        // list under a resting pointer, the row arriving under it
        // must not take the cursor back.
        onMouseMove={() => {
          if (i !== cursor) setCursor(i)
        }}
      >
        <span className="nc-item-main">
          {renderIcon?.(item)}
          {/* an item marked veiled carries the user's own name for a thing
              (a project, a machine): privacy mode blurs it */}
          <span className={item.veiled ? 'nc-item-name pv' : 'nc-item-name'}>{markMatch(item.name, query)}</span>
          {item.tag && <span className="app-tag">{item.tag}</span>}
          {/* the catalog's second fact about the row (a model's cost
              tier): ordered after the marks so it takes the full
              width under them, see nc-item-detail */}
          {item.detail && <span className="nc-item-detail">{item.detail}</span>}
          {renderTrailing?.(item)}
          {item.toggle && (
            <span className={selected ? 'tg-switch on' : 'tg-switch'} aria-hidden="true">
              <span className="tg-knob" />
            </span>
          )}
          {selected && !item.toggle && <Check size={14} weight="bold" className="nc-check" aria-hidden="true" />}
        </span>
        {renderSubline?.(item)}
      </button>
    )
    return beside ? <div key={item.id} className="ca-add-row">{row}{beside}</div> : row
  }

  const menu = (
    <div
      ref={panelRef}
      className={`nc-menu${phone ? ' is-phone' : ''}${wide ? ' nc-menu--wide' : ''}${compact ? ' nc-menu--compact' : ''}${leaving ? ' is-out' : ''}${actions ? ' ca-add-menu' : ''}${className ? ` ${className}` : ''}`}
      role={actions ? (phone ? 'dialog' : 'menu') : mixed || controls ? 'dialog' : 'listbox'}
      aria-modal={actions && phone ? true : undefined}
      tabIndex={-1}
      aria-label={label}
      onKeyDown={onKeyDown}
    >
      {actions && onBack && <div className="ca-add-heading">
        <button type="button" onClick={onBack} aria-label="Back to Add to chat"><ArrowLeft size={20} /></button>
        <span>{label}</span>
        <button type="button" onClick={onClose} aria-label="Close Add to chat"><X size={20} /></button>
      </div>}
      {phone && !(actions && onBack) && <div className="nc-title" aria-hidden="true">{label}</div>}
      {hideSearch ? null : (
        <PickerQuery
          inputRef={searchRef}
          value={query}
          hint={searchPlaceholder}
          label={label}
          onInput={(text) => {
            setQuery(text)
            setCursor(0)
          }}
        />
      )}
      {note && <p className="nc-note">{note}</p>}
      <div className="nc-items" role={actions ? (phone ? 'menu' : undefined) : mixed ? 'group' : controls ? 'listbox' : undefined}
        aria-label={controls || (actions && phone) ? label : undefined}>
        {sections ? sections.map((section) => {
          if (!searching) flatIndex++
          const at = flatIndex
          let under = null
          return (
            <div key={section.id} className="nc-group" role="group" aria-label={section.label}>
              {searching ? <div className="nc-section is-label">{section.label}</div> : (
                <button
                  type="button"
                  className={`nc-section${at === cursor ? ' cursor' : ''}`}
                  data-section={section.id}
                  aria-expanded={section.open}
                  // The keyboard stays in the search field after a click here.
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => toggleSection(section)}
                  onMouseMove={() => {
                    if (at !== cursor) setCursor(at)
                  }}
                >
                  <CaretRight size={11} weight="bold" className="nc-section-caret" aria-hidden="true" />
                  <span>{section.label}</span>
                </button>
              )}
              <MotionFold open={section.open}>
                {section.open ? section.items.map((item) => {
                  const heads = item.subgroup && item.subgroup.id !== under
                  under = item.subgroup?.id ?? null
                  return (
                    <Fragment key={item.id}>
                      {heads && <div className="nc-subgroup">{item.subgroup.label}</div>}
                      {renderItem(item)}
                    </Fragment>
                  )
                }) : null}
              </MotionFold>
            </div>
          )
        }) : grouped.map((group) => (
          <div key={group.label ?? 'all'} className={`nc-group${actions && group.items.every(i => i.tile) ? ' ca-add-tiles' : ''}`}>
            {group.label && !actions && (
              <div className="nc-group-label">
                {group.label}
              </div>
            )}
            {group.items.map(renderItem)}
          </div>
        ))}
        {filtered.length === 0 && <div className="nc-empty">{emptyLine}</div>}
      </div>
      {controls && <div className="nc-controls">{controls}</div>}
      {footer && <div className="nc-footer">{footer}</div>}
    </div>
  )
  // The phone's page moves over its sidebar, so a sheet always leaves it.
  // Desktop menus stay inside their dialog's focus scope.
  // Pane containment keeps content responsive, but also contains fixed-position
  // descendants. Pane pickers escape it so their viewport anchors stay correct.
  return portal || phone || triggerRef.current?.closest?.('.split-body') ? createPortal(menu, document.body) : menu
}
