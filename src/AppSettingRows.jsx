import { useEffect, useId, useRef, useState } from 'react'
import { CaretDown, CaretRight, X } from '@phosphor-icons/react'
import AppSelectField from './AppSelectField.jsx'
import PickerMenu from './PickerMenu.jsx'
import Toggle from './Toggle.jsx'
import { useAnchoredPicker } from './use-anchored-picker.js'
import { Segmented } from './settings-controls.jsx'
import { chosen, foldSummary, modelWord, setChoice, setModelWord, setToggle, setValue, toggleOn, settingOf } from './app-settings-pages.js'
import {
  PERMISSION_PRESETS, PERMISSION_TOOLS, PERMISSION_WORDS, applyPreset, laterRules, permissionFor, permissionPreset, setPermission,
} from './app-permissions.js'

/** Rows that belong together. The heading is left out where the page's own says it. */
export function RowGroup({ title, note, children }) {
  return (
    <section className="as-group" aria-label={title}>
      {title && <h4>{title}</h4>}
      {note && <p className="as-note">{note}</p>}
      <div className="as-card">{children}</div>
    </section>
  )
}

export function LinkRow({ label, value, onOpen, rowRef }) {
  return (
    <button type="button" className="as-row as-row-link" onClick={onOpen} ref={rowRef}>
      <span className="as-label">{label}</span>
      {value && <span className="as-value">{value}</span>}
      <CaretRight size={13} aria-hidden="true" />
    </button>
  )
}

/** Rows that are seldom needed, one press away and still on the page. */
function FoldRow({ row, settings, children }) {
  return (
    <details className="stg-fold">
      <summary className="stg-fold-head as-row as-row-link">
        <span className="as-label">{row.label}</span>
        <span className="as-value">{foldSummary(settings, row)}</span>
        <CaretRight size={13} className="stg-fold-caret" aria-hidden="true" />
      </summary>
      <div className="stg-fold-body">{children}</div>
    </details>
  )
}

function Row({ app, label, hint, htmlFor, stack = false, children }) {
  const Label = htmlFor ? 'label' : 'span'
  return (
    <div className="as-row" data-stack={stack || undefined} data-stg={app ? `harness-${app}/${label}` : undefined}>
      <span className="as-label">
        <Label htmlFor={htmlFor}>{label}</Label>
        {hint && <small>{hint}</small>}
      </span>
      {children}
    </div>
  )
}

/** One setting. `onChange` takes the App's whole settings with it changed. */
export function SettingRow({ appId, row, settings, onChange, models }) {
  const id = useId()
  const about = { label: row.label, hint: row.hint, app: appId }
  if (row.kind === 'fold') {
    return (
      <FoldRow row={row} settings={settings}>
        {row.rows.map((each) => <SettingRow key={each.label} appId={appId} row={each} settings={settings} onChange={onChange} models={models} />)}
      </FoldRow>
    )
  }
  if (row.kind === 'model') return <ModelRow about={about} row={row} settings={settings} onChange={onChange} models={models} />
  if (row.kind === 'permissions') {
    return (
      <Row {...about} hint={permissionPreset(settings) ? undefined : 'Your own mix, set below.'}>
        <Segmented label={row.label} value={permissionPreset(settings)} options={PERMISSION_PRESETS}
          onChange={(preset) => onChange(applyPreset(settings, preset))} />
      </Row>
    )
  }
  if (row.kind === 'tools') return <ToolRows settings={settings} onChange={onChange} />
  if (row.kind === 'toggle') {
    const on = toggleOn(settings, row)
    return (
      <Row {...about}>
        <Toggle checked={on} label={row.label} onChange={() => onChange(setToggle(settings, row, !on))} />
      </Row>
    )
  }
  if (row.kind === 'choice') {
    const { id: now, options } = chosen(settings, row)
    return (
      <Row {...about}>
        <span className="as-control">
          <AppSelectField label={row.label} value={now} options={options} onChange={(value) => onChange(setChoice(settings, row, value))} />
        </span>
      </Row>
    )
  }
  const value = settingOf(settings, row)
  // A form of the setting that a field cannot hold is left to the file.
  if (value && typeof value === 'object' && !(row.kind === 'list' && Array.isArray(value) && value.every((word) => typeof word === 'string'))) {
    return <Row {...about}><span className="as-value">Set in the config file</span></Row>
  }
  if (row.kind === 'list') {
    return (
      <Row {...about} htmlFor={id} stack>
        <WordList id={id} label={row.label} placeholder={row.placeholder} lines={row.lines} words={value}
          onChange={(words) => onChange(setValue(settings, row, words.length ? words : undefined))} />
      </Row>
    )
  }
  return (
    <Row {...about} htmlFor={id}>
      <TypedField id={id} number={row.kind === 'number'} value={value ?? ''} placeholder={row.placeholder}
        onChange={(next) => onChange(setValue(settings, row, next))} />
    </Row>
  )
}

/** Kept while it is typed, and handed on when the person is done with it. */
function TypedField({ id, number, value, placeholder, onChange }) {
  const [typed, setTyped] = useState(null)
  const done = () => {
    if (typed === null) return
    setTyped(null)
    const word = typed.trim()
    if (word === String(value) || (number && word && !(Number(word) >= 0))) return
    onChange(word === '' ? undefined : number ? Number(word) : word)
  }
  return (
    <input id={id} type="text" inputMode={number ? 'decimal' : undefined} spellCheck={false} autoComplete="off"
      className={`dv-as-input as-control${number ? ' as-number' : ' pv'}`}
      value={typed ?? value} placeholder={placeholder}
      onChange={({ target }) => setTyped(target.value)} onBlur={done}
      onKeyDown={(event) => {
        if (event.key === 'Enter') done()
        else if (event.key === 'Escape' && typed !== null) {
          event.stopPropagation()
          setTyped(null)
        }
      }} />
  )
}

function ToolRows({ settings, onChange }) {
  const later = laterRules(settings)
  return (
    <>
      {PERMISSION_TOOLS.map(([tool, label]) => {
        const { word, patterns } = permissionFor(settings, tool)
        return (
          <Row key={tool} label={label} hint={patterns ? `${patterns} more ${patterns === 1 ? 'rule' : 'rules'} in the config file` : undefined}>
            <Segmented label={label} value={word} options={PERMISSION_WORDS} onChange={(next) => onChange(setPermission(settings, tool, next))} />
          </Row>
        )
      })}
      {later > 0 && <p className="as-note">{later} more {later === 1 ? 'rule' : 'rules'} in the config file can overrule these.</p>}
    </>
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
function ModelRow({ about, row, settings, onChange, models }) {
  const none = row.none ?? 'Automatic'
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
    { id: AUTOMATIC, name: none, group: '' },
    ...(word && !found ? [{ id: word, name: word, group: '', veiled: true }] : []),
    ...list.map((model) => ({
      id: model.model, name: model.display_name || model.model, group: providerOf(model.model) ?? 'Models',
    })),
  ]
  return (
    <Row {...about}>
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
          <button type="button" ref={button} className="dv-as-select-btn" aria-label={`${row.label}: ${found?.display_name ?? (word || none)}`}
            {...picker.trigger('model')}>
            <span className={found || !word ? undefined : 'pv'}>{found?.display_name ?? (word || none)}</span>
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
