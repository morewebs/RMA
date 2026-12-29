// The two things that are asked: what to do about a name that is taken, and
// whether something may go without a way back.

import { useRef } from 'react'
import { createPortal } from 'react-dom'
import { X } from '@phosphor-icons/react'
import { useDialog } from '../../dialog-focus.js'
import { useBack } from '../../use-back.js'
import { choiceWord } from './rows.js'

function Dialog({ title, onClose, children }) {
  const panelRef = useRef(null)
  useBack(true, onClose)
  useDialog(panelRef, onClose)
  return createPortal(
    <div className="dv-modal-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose() }}>
      <div className="dv-modal fm-question" data-confirm="" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label={title}>
        <div className="dv-modal-head">
          <h2 className="dv-modal-title">{title}</h2>
          <button type="button" className="dv-modal-close" aria-label="Close" onClick={onClose}><X size={14} /></button>
        </div>
        {children}
      </div>
    </div>,
    document.body,
  )
}

export default function Question({ question }) {
  const { kind, rows, answer } = question
  const none = () => answer(null)
  if (kind === 'clash') {
    const one = rows.length === 1
    return (
      <Dialog title={one ? 'This name is taken' : `${rows.length} names are taken`} onClose={none}>
        <p className="fm-question-words">
          <span className="pv">{question.folder}</span> already has {one ? <span className="pv">{rows[0].name}</span> : <>{rows.length} of these names</>}. What is replaced goes to the bin.
        </p>
        <div className="fm-question-foot">
          {question.all > rows.length && <button type="button" className="dv-act" onClick={() => answer('skip')}>Leave {one ? 'it' : 'them'} out</button>}
          <button type="button" className="dv-act" onClick={() => answer('replace')}>Replace</button>
          <button type="button" className="dv-act dv-apps-primary" onClick={() => answer('both')}>Keep both</button>
        </div>
      </Dialog>
    )
  }
  const empty = kind === 'empty-bin'
  return (
    <Dialog title={empty ? 'Empty the bin?' : `Delete ${choiceWord(rows)} for good?`} onClose={none}>
      <p className="fm-question-words">{empty ? 'Everything in it is deleted for good.' : 'The bin cannot take this, so it cannot be put back.'}</p>
      <div className="fm-question-foot">
        <button type="button" className="dv-act" onClick={none}>Cancel</button>
        <button type="button" className="dv-act dv-apps-danger" onClick={() => answer(true)}>{empty ? 'Empty the bin' : 'Delete for good'}</button>
      </div>
    </Dialog>
  )
}
