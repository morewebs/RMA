import { useEffect, useId, useRef, useState } from 'react'
import { CaretDown, CaretRight, X } from '@phosphor-icons/react'
import AppSelectField from './AppSelectField.jsx'
import PickerMenu from './PickerMenu.jsx'
import Toggle from './Toggle.jsx'
import { useAnchoredPicker } from './use-anchored-picker.js'
import { getIn, setIn } from './app-settings.js'
import { chosen, modelWord, setChoice, setModelWord, setToggle, toggleOn } from './app-settings-pages.js'

/** Rows that belong together. The heading is left out where the page's own says it. */
export function RowGroup({ title, children }) {
  return (
    <section className="as-group" aria-label={title}>
      {title && <h4>{title}</h4>}
      <div className="as-card">{children}</div>
    </section>
  )
}

export function LinkRow({ label, value, onOpen, rowRef }) {
  return (
    <button type="button" className="as-row as-row-link" onClick={onOpen} ref={rowRef}>
      <span className="as-label">{label}</span>
      {value && <span className="as-value">{value}</span>}
      <CaretRight size={14} aria-hidden="true" />
    </button>
  )
}

function Row({ label, hint, htmlFor, stack = false, children }) {
  const Label = htmlFor ? 'label' : 'span'
  return (
    <div className="as-row" data-stack={stack || undefined}>
      <span className="as-label">
        <Label htmlFor={htmlFor}>{label}</Label>
        {hint && <small>{hint}</small>}
      </span>
      {children}
    </div>
  )
}

/** One setting. `onChange` takes the App's whole settings with it changed. */
export function SettingRow({ row, settings, onChange, models }) {
  const id = useId()
  if (row.kind === 'model') return <ModelRow row={row} settings={settings} onChange={onChange} models={models} />
  if (row.kind === 'toggle') {
    const on = toggleOn(settings, row)
    return (
      <Row label={row.label} hint={row.hint}>
        <Toggle checked={on} label={row.label} onChange={() => onChange(setToggle(settings, row, !on))} />
      </Row>
    )
  }
  if (row.kind === 'choice') {
    const now = chosen(settings, row)
    return (
      <Row label={row.label} hint={row.hint}>
        <span className="as-control">
          <AppSelectField label={row.label} value={now.id}
            options={now.known ? row.options : [...row.options, { id: now.id, label: now.id }]}
            onChange={(value) => onChange(setChoice(settings, row, value))} />
        </span>
      </Row>
    )
  }
  if (row.kind === 'list') {
    return (
      <Row label={row.label} hint={row.hint} htmlFor={id} stack>
        <WordList id={id} label={row.label} placeholder={row.placeholder} lines={row.lines} words={getIn(settings, row.path)}
          onChange={(words) => onChange(setIn(settings, row.path, words.length ? words : undefined))} />
      </Row>
    )
  }
  const isNumber = row.kind === 'number'
  return (
    <Row label={row.label} hint={row.hint} htmlFor={id}>
      <input id={id} type={isNumber ? 'number' : 'text'} min={isNumber ? 0 : undefined} spellCheck={false}
        className={`dv-as-input as-control${isNumber ? ' as-number' : ' pv'}`}
        value={getIn(settings, row.path, '')} placeholder={row.placeholder}
        onChange={({ target }) => onChange(setIn(settings, row.path,
          target.value === '' ? undefined : isNumber ? Number(target.value) : target.value))} />
    </Row>
  )
}

/** Names or paths, one at a time. */
function WordList({ id, label, words, placeholder, lines = false, onChange }) {
  const [text, setText] = useState('')
  const input = useRef(null)
  const has = Array.isArray(words) ? words : []
  const add = () => {
    const more = text.split(lines ? '\n' : ',').map((word) => word.trim()).filter((word) => word && !has.includes(word))
    if (more.length) onChange([...has, ...new Set(more)])
    setText('')
  }
  return (
    <div className="as-words">
      {has.map((word, index) => (
        <span className="as-word" key={`${index}:${word}`}>
          <span className="pv">{String(word)}</span>
          <button type="button" aria-label={`Remove ${word} from ${label}`} onClick={() => {
            input.current?.focus()
            onChange(has.filter((_, at) => at !== index))
          }}><X size={11} weight="bold" aria-hidden="true" /></button>
        </span>
      ))}
      <input id={id} ref={input} value={text} spellCheck={false} autoComplete="off"
        placeholder={has.length ? 'Add another' : placeholder}
        onChange={({ target }) => setText(target.value)}
        onBlur={add}
        onKeyDown={(event) => {
          if (event.key === 'Enter' || (event.key === ',' && !lines)) {
            event.preventDefault()
            add()
          } else if (event.key === 'Backspace' && !text && has.length) onChange(has.slice(0, -1))
        }} />
    </div>
  )
}

const AUTOMATIC = '\u0000automatic'
const providerOf = (word) => (word.includes('/') ? word.slice(0, word.indexOf('/')) : null)

/** A model out of the App's own list, or one typed by its ID. */
function ModelRow({ row, settings, onChange, models }) {
  const picker = useAnchoredPicker('app-setting')
  const [typing, setTyping] = useState(null)
  const input = useRef(null)
  const button = useRef(null)
  const back = useRef(false)
  const word = modelWord(settings, row)
  const list = models.list ?? []
  const found = list.find((model) => model.model === word)
  const isTyping = typing !== null
  useEffect(() => {
    if (isTyping) input.current?.focus()
    else if (back.current) {
      back.current = false
      button.current?.focus()
    }
  }, [isTyping])
  const finish = (save) => {
    if (save && typing !== null && typing.trim() !== word) onChange(setModelWord(settings, row, typing))
    setTyping(null)
  }
  const items = [
    { id: AUTOMATIC, name: 'Automatic', group: '' },
    ...(word && !found ? [{ id: word, name: word, group: '', veiled: true }] : []),
    ...list.map((model) => ({
      id: model.model, name: model.display_name || model.model, group: providerOf(model.model) ?? 'Models',
    })),
  ]
  return (
    <Row label={row.label}>
      {isTyping ? (
        <input ref={input} className="dv-as-input as-control pv" aria-label={`${row.label}, model ID`} spellCheck={false}
          value={typing} placeholder="provider/model"
          onChange={({ target }) => setTyping(target.value)}
          onBlur={() => finish(true)}
          onKeyDown={(event) => {
            if (event.key !== 'Enter' && event.key !== 'Escape') return
            event.preventDefault()
            event.stopPropagation()
            back.current = true
            finish(event.key === 'Enter')
          }} />
      ) : (
        <span className="as-control">
          <button type="button" ref={button} className="dv-as-select-btn" aria-label={`${row.label}: ${found?.display_name ?? (word || 'Automatic')}`}
            {...picker.trigger('model')}>
            <span className={found || !word ? undefined : 'pv'}>{found?.display_name ?? (word || 'Automatic')}</span>
            <CaretDown size={13} aria-hidden="true" />
          </button>
          {picker.isOpen('model') && (
            <PickerMenu label="Model" items={items} groups={list.length ? [] : null} selectedId={word || AUTOMATIC}
              hideSearch={list.length < 7}
              note={models.loading ? 'Loading models…' : models.failed ? 'The model list did not load.' : undefined}
              onChoose={(id) => {
                picker.close()
                onChange(setModelWord(settings, row, id === AUTOMATIC ? '' : id))
              }}
              footer={<button type="button" onClick={() => {
                picker.close()
                setTyping(word)
              }}>Type a model ID</button>}
              {...picker.menu} />
          )}
        </span>
      )}
    </Row>
  )
}
