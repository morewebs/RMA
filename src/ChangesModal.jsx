// "Changes in this chat": every file a harness reported changing in the
// chat on screen, gathered from the transcript's own tool items.
//
// A chat draws a good split diff inside each tool card (diff.js) and then
// loses the shape of it across turns, so reviewing a long chat means
// scrolling and remembering. changes.js folds those same items by file;
// this modal is the list that fold produces, plus one file's diff at a
// time. That side reads; it never stages, commits or reverts, and it says
// so, because the numbers come from what a harness put in a tool input
// rather than from the disk. The Git side (GitPanel.jsx) is the disk: the
// chat's folder as git sees it, with commit, push and a pull request.
//
// Reviewers can attach inline line or line-range comments on any shown diff
// row and send the whole batch into the chat's composer as structured Markdown
// (diff-annotations.js) without losing unsaved composer text.
//
// The chat's own view mounts it and holds whether it is open. Anything else
// asks for it by the chat's id, through the request below. Where the chat has
// the room (`dock`) it stands beside the messages and the chat stays usable;
// elsewhere it is a dialog over it.

import { Fragment, useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { ArrowLeft, PaperPlaneTilt, PencilSimple, Plus, TrashSimple, X } from '@phosphor-icons/react'
import { fileChanges } from './changes.js'
import { composerDrafts } from './composer-drafts.js'
import { insertToComposer, inserterKey } from './composer-insert.js'
import {
  addAnnotation,
  annotationsForRow,
  buildHunkExcerpt,
  clearAnnotations,
  countAnnotations,
  deliverAnnotationsToChat,
  formatAnnotationsMarkdown,
  loadAnnotations,
  numberDiffRows,
  removeAnnotation,
  saveAnnotations,
  updateAnnotation,
} from './diff-annotations.js'
import GitPanel from './GitPanel.jsx'
import FilePath from './FilePath.jsx'
import { harnessName } from './harness-names.js'
import { useConsole } from './state/console.jsx'
import { MAX_RENDER_ROWS, capRows } from './render-budget.js'
import { useBack } from './use-back.js'
import { captureOpener, focusOpener, useDialog } from './dialog-focus.js'
import { useLinger } from './use-linger.js'
import './devices.css'
// Its own sheet, imported here rather than borrowed from the sidebar: the
// review belongs to the dialog, not to whatever happens to be mounted
// beside it.
import './changes.css'

// The same shape as popups.js, kept here because the thing it opens is this
// review and nothing else. Each open chat has one, so a request names its
// chat, and every other chat's review lets it pass.
const listeners = new Set()

/**
 * Open the review for a chat.
 * `side` is 'chat' (what the App reported) or 'git' (the folder itself).
 */
export function openChanges(chatId, side = 'chat') {
  for (const fn of listeners) fn(chatId, side)
}

const OP_WORD = { added: 'added', edited: 'edited', deleted: 'deleted' }

function countWords(n) {
  return n === 1 ? '1 edit' : `${n} edits`
}

function commentWords(n) {
  return n === 1 ? '1 comment' : `${n} comments`
}

function lineRangeLabel(startLine, endLine, side) {
  const lo = Math.min(startLine, endLine)
  const hi = Math.max(startLine, endLine)
  const span = lo === hi ? `L${lo}` : `L${lo}-L${hi}`
  return side === 'left' ? `${span} (old)` : span
}

// The two counts a reviewer reads first: lines added, lines removed. Each
// carries its own colour so the pair reads at a glance, which is why the
// word travels with the class rather than being inferred from its position.
function lineWords(file) {
  const words = []
  if (file.addedLines > 0) words.push({ word: `+${file.addedLines}`, cls: 'chg-plus' })
  if (file.removedLines > 0) words.push({ word: `-${file.removedLines}`, cls: 'chg-minus' })
  return words
}

function statusWord(status) {
  if (status === 'failed') return 'last report failed'
  if (status === 'running') return 'in flight'
  return null
}

function rowIndexForLine(numbered, side, lineNumber, fallback) {
  const match = numbered.find((entry) => (side === 'left' ? entry.leftLine : entry.rightLine) === lineNumber)
  return match ? match.index : fallback
}

function maxSideLine(numbered, side) {
  let max = 0
  for (const entry of numbered) {
    const line = side === 'left' ? entry.leftLine : entry.rightLine
    if (line != null && line > max) max = line
  }
  return max
}

function lineInSaved(annotations, fileKey, partIndex, side, line) {
  if (line == null) return false
  return annotations.some(
    (item) =>
      item.fileKey === fileKey &&
      item.partIndex === partIndex &&
      item.side === side &&
      line >= item.startLine &&
      line <= item.endLine,
  )
}

function lineInComposer(composer, fileKey, partIndex, side, line) {
  if (!composer || line == null) return false
  if (composer.fileKey !== fileKey || composer.partIndex !== partIndex || composer.side !== side) return false
  const lo = Math.min(composer.startLine, composer.endLine)
  const hi = Math.max(composer.startLine, composer.endLine)
  return line >= lo && line <= hi
}

function DiffRows({
  rows,
  fileKey,
  filePath,
  partIndex,
  annotations,
  composer,
  editing,
  onStartComment,
  onChangeComposer,
  onSaveComposer,
  onCancelComposer,
  onStartEdit,
  onChangeEdit,
  onSaveEdit,
  onCancelEdit,
  onDeleteAnnotation,
}) {
  const { rows: shown, hidden } = capRows(rows)
  const numbered = useMemo(() => numberDiffRows(shown), [shown])
  const maxLeft = useMemo(() => maxSideLine(numbered, 'left'), [numbered])
  const maxRight = useMemo(() => maxSideLine(numbered, 'right'), [numbered])

  if (rows.length === 0) {
    // A report can arrive with both sides identical; the card draws no row
    // for it, and an empty box would look like a fault.
    return <p className="chg-note">No lines differ in this report.</p>
  }

  const anchorRowForComposer =
    composer && composer.fileKey === fileKey && composer.partIndex === partIndex
      ? rowIndexForLine(
          numbered,
          composer.side,
          Math.max(composer.startLine, composer.endLine),
          composer.endRowIndex,
        )
      : -1

  return (
    <>
      <div className="chg-diff">
        {numbered.map((entry) => {
          const { row, index: i, leftLine, rightLine } = entry
          const rowComments = annotationsForRow(annotations, fileKey, partIndex, leftLine, rightLine)
          const showComposer = anchorRowForComposer === i
          const leftEmpty = row.left.kind == null && row.left.text === ''
          const rightEmpty = row.right.kind == null && row.right.text === ''
          // Unchanged on both sides: one column shows it once.
          const same = !leftEmpty && !rightEmpty && row.left.kind !== 'del' && row.right.kind !== 'add'
          const leftSelected = lineInComposer(composer, fileKey, partIndex, 'left', leftLine)
          const rightSelected = lineInComposer(composer, fileKey, partIndex, 'right', rightLine)
          const leftAnnotated = lineInSaved(annotations, fileKey, partIndex, 'left', leftLine)
          const rightAnnotated = lineInSaved(annotations, fileKey, partIndex, 'right', rightLine)

          return (
            <Fragment key={i}>
              <div className="chg-diff-row">
                {/* A side that has nothing at this row keeps its cell on a wide
                    window, so the two columns stay aligned; the class lets a
                    phone drop it rather than paint a blank line. */}
                <div
                  className={`chg-side${leftEmpty ? ' chg-cell--none' : ''}${same ? ' chg-side--same' : ''}${
                    row.left.kind === 'del' ? ' chg-cell--del' : ''
                  }${leftSelected ? ' chg-side--selected' : ''}${
                    leftAnnotated ? ' chg-side--annotated' : ''
                  }`}
                >
                  <span className="chg-gutter">
                    {leftLine != null && (
                      <button
                        type="button"
                        className="chg-gutter-add"
                        title={`Comment on old line ${leftLine} (Shift-click to extend range)`}
                        aria-label={`Add comment on ${filePath} old line ${leftLine}`}
                        onClick={(e) =>
                          onStartComment({
                            fileKey,
                            filePath,
                            partIndex,
                            side: 'left',
                            rowIndex: i,
                            line: leftLine,
                            maxLine: maxLeft,
                            numbered,
                            extend: e.shiftKey,
                          })
                        }
                      >
                        <Plus size={10} weight="bold" aria-hidden="true" />
                      </button>
                    )}
                    <span className="chg-lno" aria-hidden="true">
                      {leftLine ?? ''}
                    </span>
                  </span>
                  <span className={`chg-cell${leftEmpty ? ' chg-cell--none' : ''}`}>{row.left.text}</span>
                </div>
                <div
                  className={`chg-side${rightEmpty ? ' chg-cell--none' : ''}${
                    row.right.kind === 'add' ? ' chg-cell--add' : ''
                  }${rightSelected ? ' chg-side--selected' : ''}${
                    rightAnnotated ? ' chg-side--annotated' : ''
                  }`}
                >
                  <span className="chg-gutter">
                    {rightLine != null && (
                      <button
                        type="button"
                        className="chg-gutter-add"
                        title={`Comment on line ${rightLine} (Shift-click to extend range)`}
                        aria-label={`Add comment on ${filePath} line ${rightLine}`}
                        onClick={(e) =>
                          onStartComment({
                            fileKey,
                            filePath,
                            partIndex,
                            side: 'right',
                            rowIndex: i,
                            line: rightLine,
                            maxLine: maxRight,
                            numbered,
                            extend: e.shiftKey,
                          })
                        }
                      >
                        <Plus size={10} weight="bold" aria-hidden="true" />
                      </button>
                    )}
                    <span className="chg-lno" aria-hidden="true">
                      {rightLine ?? ''}
                    </span>
                  </span>
                  <span className={`chg-cell${rightEmpty ? ' chg-cell--none' : ''}`}>{row.right.text}</span>
                </div>
              </div>

              {rowComments.map((item) => {
                const isEditing = editing?.id === item.id
                return (
                  <div key={item.id} className="chg-comment">
                    <div className="chg-comment-head">
                      <span className="chg-comment-anchor">
                        {lineRangeLabel(item.startLine, item.endLine, item.side)}
                      </span>
                      {!isEditing && (
                        <span className="chg-comment-actions">
                          <button
                            type="button"
                            className="chg-comment-btn"
                            onClick={() => onStartEdit(item)}
                            aria-label={`Edit comment on ${lineRangeLabel(item.startLine, item.endLine, item.side)}`}
                          >
                            <PencilSimple size={11} aria-hidden="true" />
                            Edit
                          </button>
                          <button
                            type="button"
                            className="chg-comment-btn chg-comment-btn--danger"
                            onClick={() => onDeleteAnnotation(item.id)}
                            aria-label={`Delete comment on ${lineRangeLabel(item.startLine, item.endLine, item.side)}`}
                          >
                            <TrashSimple size={11} aria-hidden="true" />
                            Delete
                          </button>
                        </span>
                      )}
                    </div>
                    {isEditing ? (
                      <div
                        className="chg-editor"
                        onKeyDown={(e) => {
                          if (e.key === 'Escape') {
                            // Consume Esc so the dialog's own layer keeps the modal open.
                            e.preventDefault()
                            e.stopPropagation()
                            onCancelEdit()
                          }
                        }}
                      >
                        <textarea
                          className="chg-editor-input"
                          rows={2}
                          autoFocus
                          value={editing.body}
                          onChange={(e) => onChangeEdit(e.target.value)}
                          onKeyDown={(e) => {
                            if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
                              e.preventDefault()
                              onSaveEdit()
                            }
                          }}
                          aria-label="Edit review comment"
                        />
                        <div className="chg-editor-foot">
                          <span className="chg-editor-hint chg-hint-keys">Ctrl+Enter to save, Esc to cancel</span>
                          <div className="chg-editor-btns">
                            <button type="button" className="chg-btn" onClick={onCancelEdit}>
                              Cancel
                            </button>
                            <button
                              type="button"
                              className="chg-btn chg-btn--primary"
                              disabled={!editing.body.trim()}
                              onClick={onSaveEdit}
                            >
                              Save
                            </button>
                          </div>
                        </div>
                      </div>
                    ) : (
                      <p className="chg-comment-body">{item.body}</p>
                    )}
                  </div>
                )
              })}

              {showComposer && (
                <div
                  className="chg-comment chg-comment--draft"
                  onKeyDown={(e) => {
                    if (e.key === 'Escape') {
                      // Close only this inline composer; the next Esc closes the dialog.
                      e.preventDefault()
                      e.stopPropagation()
                      onCancelComposer()
                    }
                  }}
                >
                  <div className="chg-comment-head">
                    <span className="chg-comment-anchor">
                      {lineRangeLabel(composer.startLine, composer.endLine, composer.side)}
                    </span>
                    {composer.maxLine > 1 && (
                      <label className="chg-range-field">
                        <span>to L</span>
                        <input
                          type="number"
                          min={1}
                          max={composer.maxLine}
                          value={composer.endLine}
                          aria-label="End line number"
                          onChange={(e) => {
                            const nextEnd = Math.max(
                              1,
                              Math.min(composer.maxLine, Math.floor(Number(e.target.value) || composer.startLine)),
                            )
                            onChangeComposer({
                              endLine: nextEnd,
                              endRowIndex: rowIndexForLine(numbered, composer.side, nextEnd, composer.startRowIndex),
                              numbered,
                            })
                          }}
                        />
                      </label>
                    )}
                  </div>
                  <div className="chg-editor">
                    <textarea
                      className="chg-editor-input"
                      rows={2}
                      autoFocus
                      placeholder="Write feedback for the agent on this line..."
                      aria-label={`Comment on ${filePath} ${lineRangeLabel(composer.startLine, composer.endLine, composer.side)}`}
                      value={composer.body}
                      onChange={(e) => onChangeComposer({ body: e.target.value })}
                      onKeyDown={(e) => {
                        if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
                          e.preventDefault()
                          onSaveComposer(numbered)
                        }
                      }}
                    />
                    <div className="chg-editor-foot">
                      <span className="chg-editor-hint chg-hint-keys">Shift-click another line for a range - Esc to cancel</span>
                      <div className="chg-editor-btns">
                        <button type="button" className="chg-btn" onClick={onCancelComposer}>
                          Cancel
                        </button>
                        <button
                          type="button"
                          className="chg-btn chg-btn--primary"
                          disabled={!composer.body.trim()}
                          onClick={() => onSaveComposer(numbered)}
                        >
                          Save
                        </button>
                      </div>
                    </div>
                  </div>
                </div>
              )}
            </Fragment>
          )
        })}
      </div>
      {hidden > 0 && (
        <p className="chg-note">Showing the first {MAX_RENDER_ROWS} rows of {rows.length}.</p>
      )}
    </>
  )
}

export default function ChangesModal({ chat, open, onOpen, dock = false }) {
  // The file whose diff is open, by the fold's own key, so a turn that keeps
  // editing it updates the open diff instead of closing it.
  const [selected, setSelected] = useState(null)
  const [annotations, setAnnotations] = useState(() => loadAnnotations(chat?.id))
  const [composer, setComposer] = useState(null)
  const [editing, setEditing] = useState(null)
  const [side, setSide] = useState('chat')
  const panelRef = useRef(null)
  // Git is read where the chat runs: this computer, or the machine that
  // executes a synced chat.
  const { apiFor, thisDevice } = useConsole()
  // One client per machine: `apiFor` makes a new one for another device on
  // every call, and the Git side reloads when its client changes.
  const gitDevice = chat?.executor && chat.executor !== thisDevice ? chat.executor : null
  const gitApi = useMemo(
    () => (typeof apiFor === 'function' ? apiFor(gitDevice) : null),
    [apiFor, gitDevice],
  )

  const commitAnnotations = useCallback(
    (updater) => {
      setAnnotations((current) => {
        const next = typeof updater === 'function' ? updater(current) : updater
        if (chat?.id) saveAnnotations(chat.id, next)
        return next
      })
    },
    [chat?.id],
  )

  useEffect(() => {
    const ask = (chatId, wanted = 'chat') => {
      if (chat?.id !== chatId) return
      setSide(wanted === 'git' ? 'git' : 'chat')
      setSelected(null)
      setComposer(null)
      setEditing(null)
      onOpen(true)
    }
    listeners.add(ask)
    return () => {
      listeners.delete(ask)
    }
  }, [chat?.id, onOpen])

  // The review belongs to one chat, so another one closes it rather than
  // leaving one chat's files under another chat's name.
  const shownFor = useRef(chat?.id)
  useEffect(() => {
    if (shownFor.current === chat?.id) return
    shownFor.current = chat?.id
    onOpen(false)
    setSelected(null)
    setComposer(null)
    setEditing(null)
    setAnnotations(loadAnnotations(chat?.id))
  }, [chat?.id, onOpen])

  const close = () => {
    onOpen(false)
    setSelected(null)
    setComposer(null)
    setEditing(null)
  }
  // The family's shared dialog plumbing: focus in, Tab kept inside, the rest
  // of the app inert, focus back on the opener, and the Esc layer joined.
  // Android's back answers only while the review is on screen. Beside the chat
  // it is no dialog: the chat stays in reach.
  useBack(open, close)
  useDialog(panelRef, close, { open: open && !dock })
  const docked = open && dock
  const leaving = useLinger(docked)
  useDockFocus(panelRef, docked)
  const shown = open || leaving

  // Folded only while it is read: a closed review costs a long chat nothing.
  const timeline = shown ? chat?.timeline : null
  const folded = useMemo(() => fileChanges(timeline), [timeline])
  const file = selected ? folded.files.find((f) => f.key === selected) ?? null : null

  if (!chat || (!shown && !dock)) return null
  if (!shown) return <aside className="chg-dock" inert />

  const title = chat.title ?? 'this chat'
  const harness = harnessName(chat.harness) || 'the app'
  const totalComments = countAnnotations(annotations)

  const startComment = ({ fileKey, filePath, partIndex, side, rowIndex, line, maxLine, numbered, extend }) => {
    setEditing(null)
    setComposer((current) => {
      if (extend && current && current.fileKey === fileKey && current.partIndex === partIndex && current.side === side) {
        const startLine = Math.min(current.startLine, line)
        const endLine = Math.max(current.startLine, line)
        const startRowIndex = rowIndexForLine(numbered, side, startLine, Math.min(current.startRowIndex, rowIndex))
        const endRowIndex = rowIndexForLine(numbered, side, endLine, Math.max(current.startRowIndex, rowIndex))
        return {
          ...current,
          startLine,
          endLine,
          startRowIndex,
          endRowIndex,
          maxLine,
          excerpt: buildHunkExcerpt(numbered, startRowIndex, endRowIndex),
        }
      }
      return {
        fileKey,
        filePath,
        partIndex,
        side,
        startRowIndex: rowIndex,
        endRowIndex: rowIndex,
        startLine: line,
        endLine: line,
        maxLine,
        excerpt: buildHunkExcerpt(numbered, rowIndex, rowIndex),
        body: '',
      }
    })
  }

  const changeComposer = (patch) => {
    setComposer((current) => {
      if (!current) return null
      const next = { ...current, ...patch }
      if (patch.numbered) {
        next.excerpt = buildHunkExcerpt(patch.numbered, next.startRowIndex, next.endRowIndex)
        delete next.numbered
      }
      return next
    })
  }

  const saveComposer = (numbered) => {
    if (!composer || !composer.body.trim()) return
    const hunkExcerpt = numbered
      ? buildHunkExcerpt(numbered, composer.startRowIndex, composer.endRowIndex)
      : composer.excerpt
    commitAnnotations((current) =>
      addAnnotation(current, {
        filePath: composer.filePath,
        partIndex: composer.partIndex,
        startLine: composer.startLine,
        endLine: composer.endLine,
        side: composer.side,
        hunkExcerpt,
        body: composer.body,
      }),
    )
    setComposer(null)
  }

  const saveEdit = () => {
    if (!editing || !editing.body.trim()) return
    commitAnnotations((current) => updateAnnotation(current, editing.id, { body: editing.body }))
    setEditing(null)
  }

  const sendToAgent = () => {
    let next = annotations
    // Preserve an open inline edit or draft comment if the reviewer presses Send directly.
    if (editing && editing.body.trim()) {
      next = updateAnnotation(next, editing.id, { body: editing.body })
    }
    if (composer && composer.body.trim()) {
      next = addAnnotation(next, {
        filePath: composer.filePath,
        partIndex: composer.partIndex,
        startLine: composer.startLine,
        endLine: composer.endLine,
        side: composer.side,
        hunkExcerpt: composer.excerpt,
        body: composer.body,
      })
    }
    const markdown = formatAnnotationsMarkdown(next)
    if (!markdown) return
    const delivered = deliverAnnotationsToChat(chat.id, markdown, {
      inserterKey,
      insertToComposer,
      drafts: composerDrafts,
    })
    if (!delivered) return
    commitAnnotations([])
    close()
  }

  const body = (
    <>
        <div className="dv-modal-head">
          <h2 className="dv-modal-title">Changes in this chat</h2>
          <button className="dv-modal-close" onClick={close} title="Close">
            <X size={14} weight="bold" />
          </button>
        </div>

        <div className="chg-tabs" role="tablist" aria-label="Which changes">
          <button
            type="button"
            role="tab"
            className="chg-tab"
            aria-selected={side === 'chat'}
            onClick={() => setSide('chat')}
          >
            In this chat
          </button>
          <button
            type="button"
            role="tab"
            className="chg-tab"
            aria-selected={side === 'git'}
            onClick={() => setSide('git')}
          >
            Git
          </button>
        </div>

        {side === 'git' && <GitPanel chat={chat} api={gitApi} />}

        {side === 'chat' && (
        <>
        <p className="dv-modal-hint">
          As <span className="pv">{title}</span> reported them through {harness}&apos;s own tools.
          Not a git diff: the Git side shows the folder itself, and commits.
        </p>

        {folded.files.length > 0 && !file && (
          <>
            <p className="chg-summary">
              {folded.totals.files} {folded.totals.files === 1 ? 'file' : 'files'}
              {' · '}
              {countWords(folded.totals.edits)}
              {folded.totals.addedLines > 0 && (
                <span className="chg-plus"> +{folded.totals.addedLines}</span>
              )}
              {folded.totals.removedLines > 0 && (
                <span className="chg-minus"> -{folded.totals.removedLines}</span>
              )}
              {/* The counts above are what landed. A report that did not land is said
                  here rather than folded into the headline, which a reviewer reads as
                  lines that reached the disk. */}
              {folded.unlandedEdits > 0 && (
                <span className="chg-unlanded">
                  {' '}
                  plus {countWords(folded.unlandedEdits)}
                  {folded.unlandedLines > 0 ? `, ${folded.unlandedLines} lines,` : ''} in a report
                  that failed
                </span>
              )}
            </p>
            <div className="chg-list">
              {folded.files.map((entry) => {
                const status = statusWord(entry.status)
                const fileCommentCount = countAnnotations(annotations, entry.path)
                return (
                  <button
                    key={entry.key}
                    type="button"
                    className="chg-file"
                    onClick={() => {
                      setComposer(null)
                      setEditing(null)
                      setSelected(entry.key)
                    }}
                    title={entry.path}
                  >
                    <span className={`chg-op chg-op--${entry.op}`}>{OP_WORD[entry.op]}</span>
                    <span className="chg-path pv"><FilePath path={entry.path} /></span>
                    <span className="chg-counts">
                      {fileCommentCount > 0 && (
                        <span className="chg-comment-pill">{commentWords(fileCommentCount)}</span>
                      )}
                      {lineWords(entry).map((count) => (
                        <span key={count.word} className={count.cls}>
                          {count.word}
                        </span>
                      ))}
                      <span className="chg-edits">{countWords(entry.edits)}</span>
                      {status && <span className="chg-status">{status}</span>}
                    </span>
                  </button>
                )
              })}
            </div>
          </>
        )}

        {file && (
          <>
            <div className="chg-detail-head">
              <button
                type="button"
                className="chg-back"
                onClick={() => {
                  setComposer(null)
                  setEditing(null)
                  setSelected(null)
                }}
              >
                <ArrowLeft size={12} weight="bold" />
                All files
              </button>
              <span className={`chg-op chg-op--${file.op}`}>{OP_WORD[file.op]}</span>
              <span className="chg-path pv"><FilePath path={file.path} /></span>
            </div>
            <p className="chg-summary">
              {countWords(file.edits)}
              {file.addedLines > 0 && <span className="chg-plus"> +{file.addedLines}</span>}
              {file.removedLines > 0 && <span className="chg-minus"> -{file.removedLines}</span>}
              {statusWord(file.status) && (
                <span className="chg-status"> {statusWord(file.status)}</span>
              )}
              <span className="chg-summary-hint chg-hint-keys"> - Click + on any line to comment</span>
              <span className="chg-summary-hint chg-hint-touch"> Tap a line to comment</span>
            </p>
            {file.parts.map((drawn, i) => (
              <div key={i} className="chg-part">
                {file.parts.length > 1 && (
                  <p className="chg-note">
                    Report {i + 1} of {file.parts.length}
                  </p>
                )}
                <DiffRows
                  rows={drawn.rows}
                  fileKey={file.key}
                  filePath={file.path}
                  partIndex={i}
                  annotations={annotations}
                  composer={composer}
                  editing={editing}
                  onStartComment={startComment}
                  onChangeComposer={changeComposer}
                  onSaveComposer={saveComposer}
                  onCancelComposer={() => setComposer(null)}
                  onStartEdit={(item) => {
                    setComposer(null)
                    setEditing({ id: item.id, body: item.body })
                  }}
                  onChangeEdit={(body) => setEditing((current) => (current ? { ...current, body } : null))}
                  onSaveEdit={saveEdit}
                  onCancelEdit={() => setEditing(null)}
                  onDeleteAnnotation={(id) => {
                    if (editing?.id === id) setEditing(null)
                    commitAnnotations((current) => removeAnnotation(current, id))
                  }}
                />
              </div>
            ))}
          </>
        )}

        {folded.empty === 'no-edit' && (
          <p className="chg-empty">
            {folded.unread > 0
              ? 'No file changes this window can read. Some changes are in a format it does not recognise.'
              : "No file changes in this chat. Edits made through shell commands or scripts don't show here."}
          </p>
        )}
        {folded.empty === 'no-transcript' && (
          <p className="chg-empty">
            Nothing to read yet. This chat&apos;s transcript is not in this window, so its file
            changes are not here either. Open the chat once and they appear in this list.
          </p>
        )}

        {totalComments > 0 && (
          <div className="chg-batch-bar" role="region" aria-label="Review comment batch">
            <span className="chg-batch-count">
              {commentWords(totalComments)} ready for the composer
            </span>
            <div className="chg-batch-actions">
              <button
                type="button"
                className="chg-btn"
                onClick={() => {
                  setEditing(null)
                  commitAnnotations((current) => clearAnnotations(current))
                }}
              >
                Clear
              </button>
              <button type="button" className="chg-btn chg-btn--primary" onClick={sendToAgent}>
                <PaperPlaneTilt size={12} weight="bold" aria-hidden="true" />
                {commentWords(totalComments)} - Send to agent
              </button>
            </div>
          </div>
        )}
        </>
        )}
    </>
  )

  if (docked || !open) {
    return (
      <aside
        ref={panelRef}
        className={`chg-dock${docked ? ' is-open' : ''}`}
        aria-label={`Changes in ${title}`}
        tabIndex={-1}
        inert={!open}
        onKeyDown={(e) => {
          if (e.key !== 'Escape' || e.defaultPrevented) return
          e.preventDefault()
          e.stopPropagation()
          close()
        }}
      >
        <div className="chg-dock-body">{body}</div>
      </aside>
    )
  }

  return createPortal(
    <div
      className="dv-modal-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) close()
      }}
    >
      <div
        ref={panelRef}
        className="dv-modal chg-modal"
        role="dialog"
        aria-modal="true"
        aria-label={`Changes in ${title}`}
        tabIndex={-1}
      >
        {body}
      </div>
    </div>,
    document.body,
  )
}

/// Beside the chat the panel takes the focus as it opens and gives it back as
/// it goes, unless the person has moved on to something else by then.
function useDockFocus(panelRef, docked) {
  const opener = useRef(null)
  const was = useRef(false)
  if (docked && !was.current) opener.current = captureOpener(document.activeElement)
  was.current = docked
  useEffect(() => {
    if (!docked) return undefined
    const panel = panelRef.current
    panel?.focus({ preventScroll: true })
    return () => {
      const at = document.activeElement
      if (!at || at === document.body || panel?.contains(at)) focusOpener(opener.current)
    }
  }, [docked, panelRef])
}
