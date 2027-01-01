import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import { CaretRight, ChatDots } from '@phosphor-icons/react'
import { questionOutcome, submitQuestion } from './chat-question.js'
import { questionDrafts } from './question-drafts.js'
import { errorCopy } from './error-copy.js'
import { haptic } from './haptics.js'
import './question-card.css'

function QuestionHistory({ item, model, by }) {
  const { label, answers, text } = questionOutcome(item, model)
  const preview = text || answers.filter((group) => group.length).map((group) => group.join(', ')).join(' · ')
  return (
    <details className="cv-question-history">
      <summary>
        <CaretRight size={13} aria-hidden="true" />
        <span className="cv-question-summary pv" dir="auto">{model.fields[0].text}</span>
        <span className="cv-question-result">{model.fields.length > 1 ? `${model.fields.length} questions · ` : ''}{label}</span>
        {by}
        {preview && <span className="cv-question-preview pv">{preview}</span>}
      </summary>
      <div className="cv-question-record">
        {text && <p className="cv-question-answer pv" dir="auto">{text}</p>}
        {model.fields.map((field, i) => (
          <div key={i}>
            <p className="cv-question-text pv" dir="auto">{field.text}</p>
            {answers[i]?.length > 0 && <p className="cv-question-answer pv" dir="auto">{answers[i].join(', ')}</p>}
            {field.options.length > 0 && <ul>{field.options.map((option, index) => (
              <li key={index} className="pv" dir="auto">{option.label}{option.description && <small>{option.description}</small>}</li>
            ))}</ul>}
          </div>
        ))}
      </div>
    </details>
  )
}

function QuestionForm({ item, model, onAnswer, busy, reachable }) {
  const id = useId()
  const initial = useMemo(() => ({
    step: 0,
    values: model.fields.map((field) => ({ selected: [], other: false, text: field.initialText ?? '' })),
  }), [model])
  const draft = useSyncExternalStore(questionDrafts.subscribe, () => questionDrafts.read(item.id) ?? initial)
  const { step, values } = draft
  const batch = model.fields.length > 1
  const last = step === model.fields.length - 1
  const field = model.fields[step]
  const value = values[step]
  const type = field.multiple ? 'checkbox' : 'radio'
  const [sending, setSending] = useState(false)
  const [error, setError] = useState(null)
  const inFlight = useRef(false)
  const heading = useRef(null)
  const focusStep = useRef(false)
  const custom = useRef(null)
  const focusOther = useRef(false)
  const disabled = busy || sending || !reachable
  const groups = model.fields.map((field, i) => {
    const value = values[i]
    const selected = value.selected.map((index) => field.options[index].id)
    return value.other || field.textOnly ? [...selected, value.text.trim()].filter(Boolean) : selected
  })
  const answered = groups.map((group, i) => group.length > 0 && (!values[i].other || Boolean(values[i].text.trim())))
  const ready = last ? answered.every(Boolean) : answered[step]
  const update = (next) => questionDrafts.write(item.id, (previous = initial) => ({
    ...previous,
    values: previous.values.map((value, i) => i === step ? { ...value, ...next } : value),
  }))
  useLayoutEffect(() => {
    if (!focusStep.current) return
    focusStep.current = false
    heading.current?.focus({ preventScroll: true })
    heading.current?.closest('.cv-question')?.scrollIntoView({ block: 'start' })
  }, [step])
  useLayoutEffect(() => {
    if (!focusOther.current) return
    focusOther.current = false
    custom.current?.focus()
  }, [value.other])
  const goTo = (next) => {
    focusStep.current = true
    setError(null)
    questionDrafts.write(item.id, (previous = initial) => ({ ...previous, step: next }))
  }
  const advance = async (skip = false) => {
    if (disabled || inFlight.current || (!skip && !ready)) return
    if (!skip && !last) {
      goTo(step + 1)
      return
    }
    haptic('confirm')
    inFlight.current = true
    setSending(true)
    setError(null)
    try {
      await onAnswer(item.id, submitQuestion(model, skip ? null : groups))
      questionDrafts.clear(item.id)
    } catch (err) {
      setError(errorCopy(err))
      inFlight.current = false
      setSending(false)
    }
  }
  return (
    <form className="cv-question-form" aria-label="Question from the App" aria-busy={sending}
      onSubmit={(event) => { event.preventDefault(); advance() }}
      onKeyDown={(event) => {
        if (event.key !== 'Enter' || event.shiftKey || event.nativeEvent.isComposing || event.keyCode === 229) return
        if (event.ctrlKey || event.metaKey || (value.other && event.target === custom.current && !event.altKey)) {
          event.preventDefault()
          if (!event.repeat) advance()
        }
      }}>
      <div className="cv-question-header">
        <div className="cv-question-status" role="status"><ChatDots size={16} aria-hidden="true" />Needs your input</div>
        {batch && <span id={`${id}-progress`} className="cv-question-progress">Question {step + 1} of {model.fields.length}</span>}
      </div>
      <fieldset key={step} disabled={disabled}>
        <legend ref={heading} tabIndex={batch ? -1 : undefined} aria-describedby={batch ? `${id}-progress` : undefined}
          className="cv-question-text pv" dir="auto">{field.text}</legend>
        {field.multiple && <p className="cv-question-hint">Choose one or more</p>}
        {field.options.map((option, index) => (
          <label className="cv-question-option" key={index}>
            <input type={type} name={`${id}-${step}`} checked={value.selected.includes(index)}
              onChange={(event) => update(field.multiple
                ? { selected: event.target.checked ? [...value.selected, index] : value.selected.filter((n) => n !== index) }
                : { selected: [index], other: false })} />
            <span className="pv" dir="auto">{option.label}{option.description && <small>{option.description}</small>}</span>
          </label>
        ))}
        {field.other && !field.textOnly && (
          <label className="cv-question-option">
            <input type={type} name={`${id}-${step}`} checked={value.other}
              onClick={() => { if (!field.multiple && value.other) custom.current?.focus() }}
              onChange={(event) => {
                focusOther.current = event.target.checked
                update({ other: event.target.checked, ...(!field.multiple && { selected: [] }) })
              }} />
            <span>Other</span>
          </label>
        )}
        {(field.textOnly || value.other) && (
          <label className="cv-question-free-text">
            <span>Your answer</span>
            <textarea ref={custom} className="cv-question-custom pv" dir="auto" rows={2} value={value.text}
              placeholder={field.placeholder || undefined}
              onChange={(event) => update({ text: event.target.value })} />
          </label>
        )}
        {!field.options.length && !field.textOnly && !field.other &&
          <p className="cv-question-hint">{model.unsupportedForm
            ? 'RMA can’t answer this form. You can stop the reply.'
            : 'This App didn’t offer an answer RMA can send. You can stop the reply.'}</p>}
      </fieldset>
      {!reachable && <p className="cv-question-hint">Reconnect to the device running this chat to answer.</p>}
      {error && <p className="cv-question-error" role="alert">{error}</p>}
      <div className={batch ? 'cv-question-actions cv-question-steps' : 'cv-question-actions'}>
        {model.canSkip && <button className="cv-question-skip" type="button" disabled={disabled}
          onClick={() => advance(true)}>{batch ? 'Skip all' : 'Skip'}</button>}
        {step > 0 && <button className="cv-question-back" type="button" disabled={disabled} onClick={() => goTo(step - 1)}>Back</button>}
        <button className="cv-question-submit" type="submit" aria-keyshortcuts="Control+Enter Meta+Enter"
          disabled={disabled || !ready}>
          {sending ? 'Sending…' : !last ? 'Next' : batch ? 'Send answers' : 'Send answer'}
        </button>
      </div>
    </form>
  )
}

export default function QuestionCard({ item, model, onAnswer, busy, reachable, by = null }) {
  useEffect(() => {
    if (!item.pending) questionDrafts.clear(item.id)
  }, [item.id, item.pending])
  return (
    <section data-live-question={item.pending ? item.id : undefined} data-search-message={item.id} className="cv-node cv-question" tabIndex={-1}>
      {item.pending
        ? <QuestionForm item={item} model={model} onAnswer={onAnswer} busy={busy} reachable={reachable} />
        : <QuestionHistory item={item} model={model} by={by} />}
    </section>
  )
}
