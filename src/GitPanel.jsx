// The Git side of the Changes view: the chat's folder as git sees it, read
// on the machine that runs the chat. The branch line, the changed files, the
// real diff against HEAD (untracked files included), and the three things a
// reviewer does next: commit, push, open a pull request. A chat that started
// in its own worktree can also be finished here: it moves back to its folder
// and the clean worktree goes.
//
// Nothing here forces: the daemon refuses a commit while a turn runs, a push
// never forces, and a worktree with uncommitted files is never removed. Every
// refusal is shown in the daemon's own words, in a slot that is always there
// so nothing above it moves when one appears.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { ArrowSquareOut, ArrowsClockwise, GitBranch, GitCommit, GitPullRequest, UploadSimple } from '@phosphor-icons/react'
import {
  branchLine,
  changeWord,
  defaultCommitMessage,
  defaultPullRequest,
  diffRows,
  fileCount,
  gitActions,
} from './chat-git.js'
import { errorCopy } from './error-copy.js'
import { openExternal } from './platform.js'
import FilePath from './FilePath.jsx'
import './git-panel.css'

export default function GitPanel({ chat, api }) {
  const [status, setStatus] = useState(null)
  const [loading, setLoading] = useState(true)
  const [diff, setDiff] = useState(null)
  const [diffOpen, setDiffOpen] = useState(false)
  const [message, setMessage] = useState(() => defaultCommitMessage(chat?.title))
  const [pr, setPr] = useState(null)
  const [busy, setBusy] = useState(null)
  const [note, setNote] = useState(null)
  // Files git ignores that would go with the worktree, once the daemon has
  // named them: removal waits for a second, explicit yes.
  const [ignored, setIgnored] = useState(null)
  const alive = useRef(true)
  useEffect(() => {
    alive.current = true
    return () => {
      alive.current = false
    }
  }, [])

  const chatId = chat?.id
  const reload = useCallback(async () => {
    if (!api || !chatId) return null
    setLoading(true)
    try {
      const next = await api.chatGit(chatId)
      if (alive.current) setStatus(next)
      return next
    } catch (err) {
      if (alive.current) setStatus({ repository: false, reason: errorCopy(err) })
      return null
    } finally {
      if (alive.current) setLoading(false)
    }
  }, [api, chatId])

  useEffect(() => {
    setStatus(null)
    setDiff(null)
    setDiffOpen(false)
    setPr(null)
    setNote(null)
    setIgnored(null)
    setMessage(defaultCommitMessage(chat?.title))
    reload()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chatId, reload])

  const loadDiff = useCallback(async () => {
    if (!api || !chatId) return
    setBusy('diff')
    try {
      const answer = await api.chatGitDiff(chatId)
      if (alive.current) setDiff(answer)
    } catch (err) {
      if (alive.current) setNote({ tone: 'error', text: errorCopy(err) })
    } finally {
      if (alive.current) setBusy(null)
    }
  }, [api, chatId])

  const act = useCallback(
    async (kind, run, done) => {
      setBusy(kind)
      setNote(null)
      try {
        const answer = await run()
        if (!alive.current) return
        setNote(done(answer))
        setDiff(null)
        setDiffOpen(false)
        await reload()
      } catch (err) {
        if (alive.current) setNote({ tone: 'error', text: errorCopy(err) })
      } finally {
        if (alive.current) setBusy(null)
      }
    },
    [reload],
  )

  const actions = useMemo(() => gitActions(status), [status])
  const rows = useMemo(() => (diff ? diffRows(diff.diff) : null), [diff])
  const files = status?.files ?? []
  const total = status?.files_total ?? files.length

  const commit = () =>
    act(
      'commit',
      () => api.chatGitCommit(chatId, message),
      (a) => ({ tone: 'ok', text: `Committed ${a.sha}: ${a.subject}` }),
    )
  const push = () =>
    act(
      'push',
      () => api.chatGitPush(chatId),
      (a) => ({ tone: 'ok', text: `Pushed ${a.branch} to ${a.remote}.` }),
    )
  const openPr = () =>
    act(
      'pr',
      () => api.chatGitPullRequest(chatId, pr),
      (a) => {
        setPr(null)
        return { tone: 'ok', text: a.draft ? 'Draft pull request opened.' : 'Pull request opened.', url: a.url }
      },
    )
  const removeWorktree = async (discardIgnored = false) => {
    setBusy('remove')
    setNote(null)
    try {
      const answer = await api.chatGitRemoveWorktree(chatId, { discardIgnored })
      if (!alive.current) return
      setIgnored(null)
      setNote({ tone: 'ok', text: answer.note })
      setDiff(null)
      setDiffOpen(false)
      await reload()
    } catch (err) {
      if (!alive.current) return
      if (err?.code === 'ignored-files' && Array.isArray(err.body?.ignored)) {
        setIgnored({ list: err.body.ignored, total: err.body.ignored_total ?? err.body.ignored.length })
      } else {
        setNote({ tone: 'error', text: errorCopy(err) })
      }
    } finally {
      if (alive.current) setBusy(null)
    }
  }

  if (!api) {
    return <p className="gp-empty">Git is read on the computer that runs this chat, which this device can't reach.</p>
  }

  return (
    <div className="gp" aria-busy={loading || busy ? 'true' : undefined}>
      <div className="gp-head">
        <GitBranch size={14} aria-hidden="true" />
        <span className="gp-branch pv" title={status?.root ?? undefined}>
          {status ? branchLine(status) ?? 'Not a git repository' : 'Reading git…'}
        </span>
        {status?.worktree && <span className="gp-tag">own worktree</span>}
        <button type="button" className="chg-btn gp-refresh" onClick={reload} disabled={loading} title="Read git again">
          <ArrowsClockwise size={12} aria-hidden="true" />
        </button>
      </div>

      {status?.repository === false && <p className="gp-empty">{status.reason}</p>}

      {status?.repository && (
        <>
          <p className="chg-summary">
            {total === 0 ? 'No uncommitted changes' : `${fileCount(total)} changed`}
            {status.files_truncated && <span className="chg-summary-hint"> (first {files.length} shown)</span>}
          </p>
          {files.length > 0 && (
            <div className="chg-list gp-files">
              {files.map((f) => (
                <div key={`${f.from ?? ''}>${f.path}`} className="chg-file gp-file" title={f.path}>
                  <span className={`chg-op gp-op--${f.change}`}>{changeWord(f.change)}</span>
                  <span className="chg-path pv">{f.from ? `${f.from} → ${f.path}` : <FilePath path={f.path} />}</span>
                  <span className="chg-counts">{f.staged && <span className="chg-status">staged</span>}</span>
                </div>
              ))}
            </div>
          )}

          {total > 0 && (
            <div className="gp-diff-bar">
              <button
                type="button"
                className="chg-btn"
                aria-expanded={diffOpen}
                disabled={busy === 'diff'}
                onClick={() => {
                  const next = !diffOpen
                  setDiffOpen(next)
                  if (next && !diff) loadDiff()
                }}
              >
                {diffOpen ? 'Hide the diff' : 'Show the diff'}
              </button>
              {diff?.truncated && <span className="chg-summary-hint">The diff is long; the first 512 KB is shown.</span>}
            </div>
          )}
          {diffOpen && rows && (
            <div className="gp-diff pv" role="region" aria-label="Diff against the last commit">
              {rows.rows.map((r, i) => (
                <div key={i} className={`gp-row gp-row--${r.kind}`}>
                  {r.kind === 'add' ? '+' : r.kind === 'del' ? '-' : r.kind === 'ctx' ? ' ' : ''}
                  {r.text}
                </div>
              ))}
              {rows.cut > 0 && <div className="gp-row gp-row--meta">{rows.cut} more lines are not drawn.</div>}
            </div>
          )}

          <div className="gp-commit">
            <label className="gp-label" htmlFor={`gp-msg-${chatId}`}>
              Commit message
            </label>
            <textarea
              id={`gp-msg-${chatId}`}
              className="chg-editor-input gp-message"
              value={message}
              onChange={(e) => setMessage(e.target.value)}
              placeholder="What changed, in a line"
              rows={2}
            />
            <div className="gp-buttons">
              <button
                type="button"
                className="chg-btn chg-btn--primary"
                onClick={commit}
                disabled={!actions.commit.ok || !message.trim() || Boolean(busy)}
                title={actions.commit.why ?? 'Stage every change and commit'}
              >
                <GitCommit size={13} aria-hidden="true" />
                {busy === 'commit' ? 'Committing…' : 'Commit all'}
              </button>
              <button
                type="button"
                className="chg-btn"
                onClick={push}
                disabled={!actions.push.ok || Boolean(busy)}
                title={actions.push.why ?? 'Push this branch'}
              >
                <UploadSimple size={13} aria-hidden="true" />
                {busy === 'push' ? 'Pushing…' : 'Push'}
              </button>
              <button
                type="button"
                className="chg-btn"
                onClick={() => setPr((open) => (open ? null : defaultPullRequest(status, chat?.title)))}
                disabled={!actions.pr.ok || Boolean(busy)}
                aria-expanded={Boolean(pr)}
                title={actions.pr.why ?? 'Open a pull request on GitHub'}
              >
                <GitPullRequest size={13} aria-hidden="true" />
                Pull request
              </button>
              {status.worktree && (
                <button
                  type="button"
                  className="chg-btn gp-remove"
                  onClick={() => removeWorktree(false)}
                  disabled={Boolean(busy) || status.busy || total > 0}
                  title={
                    total > 0
                      ? 'Commit or discard the changes first: a worktree with uncommitted files is never removed'
                      : 'Move the chat back to its folder and remove this worktree. Its branch goes only when merged'
                  }
                >
                  {busy === 'remove' ? 'Removing…' : 'Remove worktree'}
                </button>
              )}
            </div>
          </div>

          {ignored && (
            <div className="gp-pr" role="alertdialog" aria-label="Files that go with the worktree">
              <p className="gp-label">
                Git ignores these, and they are deleted with the worktree:
              </p>
              <p className="chg-path pv gp-ignored">
                {ignored.list.join(', ')}
                {ignored.total > ignored.list.length ? ` and ${ignored.total - ignored.list.length} more` : ''}
              </p>
              <div className="gp-buttons">
                <button type="button" className="chg-btn" onClick={() => setIgnored(null)} disabled={Boolean(busy)}>
                  Keep the worktree
                </button>
                <button
                  type="button"
                  className="chg-btn chg-btn--primary"
                  onClick={() => removeWorktree(true)}
                  disabled={Boolean(busy)}
                >
                  {busy === 'remove' ? 'Removing…' : 'Remove with them'}
                </button>
              </div>
            </div>
          )}

          {pr && (
            <div className="gp-pr">
              <label className="gp-label" htmlFor={`gp-pr-title-${chatId}`}>
                Title
              </label>
              <input
                id={`gp-pr-title-${chatId}`}
                className="chg-editor-input gp-input"
                value={pr.title}
                onChange={(e) => setPr({ ...pr, title: e.target.value })}
              />
              <label className="gp-label" htmlFor={`gp-pr-body-${chatId}`}>
                Description
              </label>
              <textarea
                id={`gp-pr-body-${chatId}`}
                className="chg-editor-input"
                value={pr.body}
                rows={5}
                onChange={(e) => setPr({ ...pr, body: e.target.value })}
              />
              <div className="gp-buttons">
                <label className="gp-check">
                  <input type="checkbox" checked={pr.draft} onChange={(e) => setPr({ ...pr, draft: e.target.checked })} />
                  Draft
                </label>
                <button
                  type="button"
                  className="chg-btn chg-btn--primary"
                  onClick={openPr}
                  disabled={!pr.title.trim() || Boolean(busy)}
                >
                  {busy === 'pr' ? 'Opening…' : status.upstream && status.ahead === 0 ? 'Open pull request' : 'Push and open'}
                </button>
              </div>
            </div>
          )}
        </>
      )}

      <div className="gp-note" role="status" aria-live="polite" data-tone={note?.tone}>
        {note?.text}
        {note?.url && (
          <button type="button" className="gp-link" onClick={() => openExternal(note.url)}>
            {note.url} <ArrowSquareOut size={11} aria-hidden="true" />
          </button>
        )}
      </div>
    </div>
  )
}
