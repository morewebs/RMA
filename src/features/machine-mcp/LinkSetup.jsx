import { useEffect, useMemo, useRef, useState } from 'react'
import { ArrowSquareOut, Check, CopySimple } from '@phosphor-icons/react'
import { copySignInLink } from '../../cloud-sign-in.js'
import { openExternal } from '../../platform.js'
import { assistants } from './steps.js'

function CopyButton({ text, label, primary = false, onFail }) {
  const [copied, setCopied] = useState(false)
  useEffect(() => {
    if (!copied) return undefined
    const timer = setTimeout(() => setCopied(false), 2500)
    return () => clearTimeout(timer)
  }, [copied])
  const copy = async () => {
    const done = await copySignInLink(text, navigator.clipboard)
    setCopied(done)
    onFail(!done)
  }
  return (
    <button type="button" className={`pn-btn mm-copy${primary ? ' mm-primary' : ''}`} onClick={copy}>
      {copied ? <Check size={14} aria-hidden="true" /> : <CopySimple size={14} aria-hidden="true" />}
      {/* Both labels hold their place, so the button never changes width. */}
      <span className="mm-swap">
        <span data-off={copied || undefined}>{label}</span>
        <span data-off={!copied || undefined} role="status">{copied ? 'Copied' : ''}</span>
      </span>
    </button>
  )
}

function Steps({ assistant, shown, onFail }) {
  const { id, steps, code, note, open } = assistant
  const visit = async () => {
    try {
      onFail((await openExternal(open.url)) ? null : `Your browser did not open. Go to ${open.url}`)
    } catch {
      onFail(`Your browser did not open. Go to ${open.url}`)
    }
  }
  return (
    <div className="mm-steps" role="tabpanel" id={`mm-steps-${id}`} aria-labelledby={`mm-tab-${id}`} data-shown={shown || undefined}>
      <ol>
        {steps.map((step, index) => (
          <li key={step}>
            {step}
            {code?.after === index && (
              <div className="mm-code">
                <pre className="pv" tabIndex={shown ? 0 : -1} aria-label="Text to copy">{code.text}</pre>
                <CopyButton text={code.text} label={code.label} onFail={(failed) => onFail(failed ? 'Could not copy. Select the text and copy it by hand.' : null)} />
              </div>
            )}
          </li>
        ))}
      </ol>
      {note && <p className="pn-detail">{note}</p>}
      {open && (
        <button type="button" className="pn-btn mm-open" onClick={visit}>
          {open.label}<ArrowSquareOut size={14} aria-hidden="true" />
        </button>
      )}
    </div>
  )
}

export default function LinkSetup({ link, computer }) {
  const rows = useMemo(() => assistants(link, computer), [link, computer])
  const [chosen, setChosen] = useState('claude')
  const [trouble, setTrouble] = useState(null)
  const tabs = useRef(null)

  const choose = (id) => { setChosen(id); setTrouble(null) }
  const onKeyDown = (event) => {
    const at = rows.findIndex(({ id }) => id === chosen)
    const next = { ArrowRight: (at + 1) % rows.length, ArrowLeft: (at + rows.length - 1) % rows.length, Home: 0, End: rows.length - 1 }[event.key]
    if (next === undefined) return
    event.preventDefault()
    choose(rows[next].id)
    tabs.current.children[next].focus()
  }

  return (
    <>
      <section className="mm-section" aria-labelledby="mm-link-title" data-keep="link">
        <h3 className="stg-list-heading" id="mm-link-title">Link to this computer</h3>
        <div className="mm-link">
          <code className="pv">{link}</code>
          <CopyButton text={link} label="Copy link" primary onFail={(failed) => setTrouble(failed ? 'Could not copy. Select the link and copy it by hand.' : null)} />
        </div>
        <p className="pn-detail">Use the same link in as many assistants as you like. Each one has to sign in to your moreweb account before it can do anything.</p>
      </section>
      <section className="mm-section" aria-labelledby="mm-add-title" data-keep="add">
        <div className="mm-head">
          <h3 className="stg-list-heading" id="mm-add-title">Add it to</h3>
          <div className="mm-seg" role="tablist" aria-labelledby="mm-add-title" ref={tabs} onKeyDown={onKeyDown}>
            {rows.map(({ id, label }) => (
              <button
                key={id} type="button" role="tab" id={`mm-tab-${id}`} aria-controls={`mm-steps-${id}`}
                aria-selected={chosen === id} tabIndex={chosen === id ? 0 : -1} onClick={() => choose(id)}
              >
                {label}
              </button>
            ))}
          </div>
        </div>
        {/* Every set of steps shares one cell, so choosing another moves nothing below. */}
        <div className="mm-stack">
          {rows.map((assistant) => <Steps key={assistant.id} assistant={assistant} shown={assistant.id === chosen} onFail={setTrouble} />)}
        </div>
        <p className="mm-note" data-bad="" role="status">{trouble}</p>
      </section>
    </>
  )
}
