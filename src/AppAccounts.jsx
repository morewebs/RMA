import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from 'react'
import { ArrowDown, ArrowSquareOut, ArrowUp, CaretLeft, Desktop, DotsSixVertical, DotsThree, PencilSimple, Plus, SignIn, SignOut, Trash, User, X } from '@phosphor-icons/react'
import { usePhoneLayout } from './phone-layout.js'
import { ManagerUsage, UsagePlan, UsageRefresh } from './UsageDetails.jsx'
import { accountUsage } from './app-usage.js'
import PickerMenu from './PickerMenu.jsx'
import { useDialog } from './dialog-focus.js'
import { errorCopy } from './error-copy.js'
import { useAppAccounts } from './use-app-accounts.js'
import { useBack } from './use-back.js'
import { CHATGPT_PLAN, CHATGPT_USAGE_URL, NO_ACCOUNT_LIMITS, OWN_SIGN_IN, accountFieldError, arrangeAccounts, createNamedAppAccount, moveAccount } from './app-accounts.js'
import { hasTauri, openExternal } from './platform.js'
import { animateMotion, motionAllowed } from './workspace-motion.js'

const EASE = 'cubic-bezier(.26,.55,.16,1)'

// Rows glide to a new place instead of jumping there. Measured with
// offsetTop, which a scroll or a glide still under way does not change.
function useRowGlide(listRef, order) {
  const last = useRef({ order, tops: new Map() })
  useLayoutEffect(() => {
    const tops = new Map()
    for (const row of listRef.current?.children ?? []) {
      const id = row.dataset.account
      if (!id) continue
      tops.set(id, row.offsetTop)
      const from = last.current.tops.get(id)
      if (last.current.order === order || from == null || from === row.offsetTop || !motionAllowed()) continue
      animateMotion(row, [
        { transform: `translateY(${from - row.offsetTop}px)` },
        { transform: 'none' },
      ], { duration: 200, easing: EASE })
    }
    last.current = { order, tops }
  })
}

/** `heading` stands for "Accounts" on a page that names the App itself. */
export default function AppAccounts({ row, deviceId, apiFor, onSignIn, revision, usage, keysHere = true, machineName = null, heading = null, known = null }) {
  const { accounts: saved, actions, error: loadError, loading, refresh } = useAppAccounts(apiFor, deviceId, row.id, {
    signInRevision: revision,
    keepListWhileRefreshing: true,
    known,
  })
  const [menuId, setMenuId] = useState(null)
  const [editor, setEditor] = useState(null)
  const [accountWarning, setAccountWarning] = useState(null)
  const menuTrigger = useRef(null)
  const closeMenu = useCallback(() => setMenuId(null), [])
  const mounted = useRef(false)
  // The order a person just chose, until the machine's own list says it.
  const [chosen, setChosen] = useState(null)
  const [dragId, setDragId] = useState(null)
  const [dropAt, setDropAt] = useState(null)
  const [moved, setMoved] = useState('')
  const saving = useRef({ last: Promise.resolve(), count: 0 })
  const refocus = useRef(null)
  const listRef = useRef(null)
  const addRef = useRef(null)
  const phone = usePhoneLayout()
  const support = row.accounts
  const usesKeys = support.signIn === 'key'
  // A key is typed on the machine that keeps it, and nowhere else.
  const canConnect = !usesKeys || keysHere
  const reconnect = usesKeys ? 'Change key' : 'Reconnect'
  const where = deviceId || !hasTauri ? machineName : 'this computer'
  const accounts = arrangeAccounts(saved, chosen)
  const ids = accounts.map((account) => account.id)
  const canMove = actions.includes('reorder') && accounts.length > 1
  const canDrag = canMove && !phone
  useRowGlide(listRef, ids.join())

  useEffect(() => {
    if (!saving.current.count) setChosen(null)
  }, [saved])

  // Moving a row in the page can drop the keyboard's place in it.
  useLayoutEffect(() => {
    const wanted = refocus.current
    // A closing dialog hands focus back to the row it deletes, so wait for that row to go.
    if (!wanted || ids.includes(wanted.after)) return
    refocus.current = null
    const next = wanted.id && listRef.current?.querySelector(`[data-account="${CSS.escape(wanted.id)}"] [data-picker]`)
    ;(next || addRef.current)?.focus()
  })

  const arrange = (account, index) => {
    const next = moveAccount(ids, account.id, index)
    if (next.join() === ids.join()) return
    setChosen(next)
    setAccountWarning(null)
    setMoved(`${account.label} moved to ${next.indexOf(account.id) + 1} of ${next.length}`)
    const queue = saving.current
    queue.count += 1
    // One at a time, so quick moves land in the order they were made.
    queue.last = queue.last.then(() => apiFor(deviceId).reorderAppAccounts(row.id, next)).then(() => null, errorCopy).then((failed) => {
      queue.count -= 1
      if (!mounted.current) return
      if (failed) {
        setChosen(null)
        setAccountWarning(`The order was not saved. ${failed}`)
      }
      if (!queue.count) refresh()
    })
  }

  const drag = (account, index) => canDrag ? {
    draggable: true,
    onDragStart: (event) => {
      event.dataTransfer.effectAllowed = 'move'
      event.dataTransfer.setData('text/plain', account.label)
      closeMenu()
      setDragId(account.id)
    },
    onDragEnd: () => {
      setDragId(null)
      setDropAt(null)
    },
    onDragOver: (event) => {
      if (!dragId) return
      event.preventDefault()
      const box = event.currentTarget.getBoundingClientRect()
      setDropAt(event.clientY > box.top + box.height / 2 ? index + 1 : index)
    },
    onDrop: (event) => {
      if (!dragId) return
      event.preventDefault()
      const dragged = accounts.find((other) => other.id === dragId)
      if (dragged && dropAt != null) arrange(dragged, dropAt)
      setDragId(null)
      setDropAt(null)
    },
  } : {}
  // A line on either side of the dragged row would promise a move that isn't one.
  const dragFrom = ids.indexOf(dragId)
  const dropLine = dragFrom < 0 || dropAt === dragFrom || dropAt === dragFrom + 1 ? null : dropAt

  useEffect(() => {
    mounted.current = true
    return () => { mounted.current = false }
  }, [])

  const save = async (label) => {
    const api = apiFor(deviceId)
    let created
    let warning
    if (editor.kind === 'add') {
      created = await createNamedAppAccount(api, row.id, label)
    } else if (editor.kind === 'delete') {
      const answer = await api.removeAppAccount(row.id, editor.account.id)
      warning = (answer?.result ?? answer)?.warning
      // The button that opened this goes with the row.
      const at = ids.indexOf(editor.account.id)
      refocus.current = { id: ids[at + 1] ?? ids[at - 1], after: editor.account.id }
    } else {
      const options = editor.kind === 'rename' ? { label } : { disconnect: true }
      const answer = await api.updateAppAccount(row.id, editor.account.id, options)
      warning = (answer?.result ?? answer)?.warning
    }
    if (!mounted.current) return
    setEditor(null)
    setAccountWarning(typeof warning === 'string' ? warning : null)
    refresh()
    if (created) onSignIn(created, { newAccount: true })
  }

  return (
    <section className="dv-apps-accounts" aria-label={`${row.name} accounts`}>
      <div className="dv-apps-account-head">
        {heading ?? <h4>Accounts</h4>}
        {usage && <UsageRefresh usage={usage} app={row.id} className="dv-apps-icon-button" />}
        <button
          type="button"
          ref={addRef}
          className="dv-act"
          onClick={() => setEditor({ kind: 'add' })}
          disabled={loading || Boolean(loadError) || !canConnect}
        >
          <Plus size={15} weight="bold" />Add account
        </button>
      </div>
      {!canConnect && <p className="dv-apps-account-help">
        {row.name} accounts use a key, and keys never travel between computers. Add or change them in RMA on {machineName ? <span className="pv">{machineName}</span> : 'the computer that runs the App'}.
      </p>}
      <ul className="dv-apps-account-list" ref={listRef}>
        <AccountRow label={OWN_SIGN_IN} status={row.defaultSignin} ready={row.ready} existing
          usage={!row.usingApiKey && usage} app={row.id}>
          {(row.canSignIn || (row.chatGptSignIn && row.usingApiKey)) && <button type="button" className="dv-act" onClick={() => onSignIn(null)}>Sign in</button>}
        </AccountRow>
        {accounts.map((account, index) => {
          const ready = account.status === 'ready'
          return (
            <AccountRow key={account.id} label={account.label} status={ready ? 'Ready' : 'Needs sign-in'} ready={ready}
              usage={support.usage && usage} app={row.id} accountId={account.id} authKind={account.auth_kind}
              drag={drag(account, index)} movable={canDrag} dragging={dragId === account.id}
              drop={dropLine === index ? 'before' : dropLine === accounts.length && index === accounts.length - 1 ? 'after' : undefined}>
              {!ready && canConnect && <button type="button" className="dv-act" onClick={() => onSignIn(account)}>{usesKeys ? 'Add key' : 'Reconnect'}</button>}
              <button
                type="button"
                className="dv-apps-icon-button"
                aria-label={`Actions for ${account.label}`}
                title="Account actions"
                aria-haspopup="menu"
                aria-expanded={menuId === account.id}
                data-picker="account-actions"
                onClick={(event) => {
                  menuTrigger.current = event.currentTarget
                  setMenuId((open) => open === account.id ? null : account.id)
                }}
              >
                <DotsThree size={19} weight="bold" />
              </button>
              {menuId === account.id && (
                <PickerMenu
                  label="Account actions"
                  presentation="actions"
                  hideSearch
                  items={[
                    { id: 'rename', name: 'Rename', icon: PencilSimple },
                    ...(canMove ? [
                      { id: 'up', name: 'Move up', icon: ArrowUp, disabled: index === 0 },
                      { id: 'down', name: 'Move down', icon: ArrowDown, disabled: index === accounts.length - 1 },
                    ] : []),
                    ...(ready ? [
                      ...(canConnect ? [{ id: 'reconnect', name: reconnect, icon: SignIn }] : []),
                      { id: 'disconnect', name: 'Disconnect…', icon: SignOut },
                    ] : []),
                    ...(actions.includes('delete') ? [{ id: 'delete', name: 'Delete…', icon: Trash, tone: 'danger' }] : []),
                  ]}
                  renderIcon={({ icon: Icon }) => <Icon size={16} />}
                  onChoose={(kind) => {
                    menuTrigger.current?.focus()
                    closeMenu()
                    if (kind === 'reconnect') onSignIn(account)
                    else if (kind === 'up' || kind === 'down') {
                      refocus.current = { id: account.id }
                      arrange(account, kind === 'up' ? index - 1 : index + 2)
                    }
                    else setEditor({ kind, account })
                  }}
                  onClose={closeMenu}
                />
              )}
            </AccountRow>
          )
        })}
      </ul>
      <p className="dv-apps-account-moved" role="status">{moved}</p>
      {accounts.length > 0 && !support.usage && <p className="dv-apps-account-help">{NO_ACCOUNT_LIMITS}</p>}
      {accounts.length > 0 && !support.models && <p className="dv-apps-account-help">The model list comes from the App’s own sign-in. An added account may not have every model in it.</p>}
      {!heading && <p className="dv-apps-account-help">These {row.name} sign-ins are separate from your RMA login.</p>}
      {loading && <p className="dv-apps-account-status" role="status">Loading accounts…</p>}
      {accountWarning && <p className="dv-apps-account-help" role="status">{accountWarning}</p>}
      {loadError && (
        <div className="dv-apps-account-error">
          <p className="dv-error" role="alert">{errorCopy(loadError)}</p>
          <button type="button" className="dv-act" onClick={refresh}>Retry</button>
        </div>
      )}
      {editor && <AccountEditor editor={editor} appName={row.name} where={where} nextStep={usesKeys ? 'Continue to the key' : undefined} onSave={save} onClose={() => setEditor(null)} />}
    </section>
  )
}

/** Accounts saved for an App that can't have any now, here to be taken away. */
export function KeptAccounts({ row, deviceId, apiFor, revision }) {
  const { accounts, actions, refresh } = useAppAccounts(apiFor, deviceId, row.id, {
    signInRevision: revision,
    keepListWhileRefreshing: true,
  })
  const [editor, setEditor] = useState(null)
  const [warning, setWarning] = useState(null)
  const save = async () => {
    const api = apiFor(deviceId)
    const answer = editor.kind === 'delete'
      ? await api.removeAppAccount(row.id, editor.account.id)
      : await api.updateAppAccount(row.id, editor.account.id, { disconnect: true })
    setEditor(null)
    setWarning((answer?.result ?? answer)?.warning ?? null)
    refresh()
  }
  return <>
    <KeptAccountList name={row.name} accounts={accounts} canDelete={actions.includes('delete')} warning={warning} onEdit={setEditor} />
    {editor && <AccountEditor editor={editor} appName={row.name} onSave={save} onClose={() => setEditor(null)} />}
  </>
}

export function KeptAccountList({ name, accounts, canDelete, warning, onEdit }) {
  if (!accounts.length && !warning) return null
  return (
    <section className="dv-apps-accounts" aria-label={`Saved ${name} accounts`}>
      <div className="dv-apps-account-head"><h4>Saved accounts</h4></div>
      <p className="dv-apps-account-help">{name} can’t use these now. You can still remove their sign-ins from this machine.</p>
      <ul className="dv-apps-account-list">
        {accounts.map((account) => {
          const ready = account.status === 'ready'
          return <AccountRow key={account.id} label={account.label} status={ready ? 'Sign-in saved' : 'Signed out'} accountId={account.id} authKind={account.auth_kind}>
            {ready && <button type="button" className="dv-act" aria-label={`Disconnect ${account.label}`} onClick={() => onEdit({ kind: 'disconnect', account })}>Disconnect…</button>}
            {canDelete && <button type="button" className="dv-act" aria-label={`Delete ${account.label}`} onClick={() => onEdit({ kind: 'delete', account })}>Delete…</button>}
          </AccountRow>
        })}
      </ul>
      {warning && <p className="dv-apps-account-help" role="status">{warning}</p>}
    </section>
  )
}

function AccountRow({ label, status, ready, existing, children, usage, app, accountId, authKind, drag, movable, dragging, drop }) {
  const isPlan = authKind === CHATGPT_PLAN
  const showUsage = ready && usage && !isPlan
  return (
    <li className="dv-apps-account-row" data-account={accountId} data-movable={movable || undefined}
      data-dragging={dragging || undefined} data-drop={drop} {...drag}>
      <span className="dv-apps-account-icon" aria-hidden="true">
        {existing ? <Desktop size={17} /> : <User size={17} />}
        {movable && <DotsSixVertical className="dv-apps-account-grip" size={17} weight="bold" />}
      </span>
      <div className="dv-apps-account-name">
        <span className={existing ? undefined : 'pv'}>{label}</span>
        <div className="dv-apps-account-meta">
          <span className={`dv-apps-account-status${ready ? ' ready' : ''}`}>{status}</span>
          {isPlan && <span className="usage-plan">ChatGPT plan</span>}
          {showUsage && <UsagePlan account={accountUsage(usage.accounts, app, accountId)} />}
        </div>
      </div>
      <div className="dv-apps-account-controls">{children}</div>
      {showUsage && <ManagerUsage usage={usage} app={app} accountId={accountId} />}
    </li>
  )
}

export function ChatGPTUsageLink({ className }) {
  return <a className={className} href={CHATGPT_USAGE_URL} onClick={(event) => {
    if (!hasTauri) return
    event.preventDefault()
    void openExternal(CHATGPT_USAGE_URL).catch(() => {})
  }} target="_blank" rel="noreferrer">
    Manage usage <ArrowSquareOut size={13} aria-hidden="true" />
  </a>
}

export function AccountEditor({ editor, appName, where = null, plan, nextStep = 'Continue to sign-in', onSave, onClose }) {
  const { kind, account } = editor
  const deleting = kind === 'delete'
  const confirming = deleting || kind === 'disconnect'
  const screen = usePhoneLayout() && !confirming
  const [label, setLabel] = useState(account?.label ?? '')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  const panelRef = useRef(null)
  const initialFocus = useRef(null)
  const errorId = useId()
  const close = () => { if (!busy) onClose() }
  useBack(true, close)
  useDialog(panelRef, close)
  useEffect(() => initialFocus.current?.focus(), [])
  const title = plan ? 'Add a ChatGPT plan account' : kind === 'add' ? `Add ${appName} account` : kind === 'rename' ? 'Rename account' : deleting ? 'Delete account' : 'Disconnect account'
  const action = kind === 'add' ? nextStep : kind === 'rename' ? 'Save name' : deleting ? 'Delete account' : 'Disconnect'

  const submit = async (event) => {
    event.preventDefault()
    if (busy || (!confirming && !label.trim())) return
    setBusy(true)
    setError(null)
    try {
      await onSave(label.trim())
    } catch (err) {
      setError(accountFieldError(err))
      setBusy(false)
    }
  }

  return (
    <div className="dv-modal-backdrop dv-hm-stack dv-apps-editor-backdrop" onMouseDown={(event) => {
      if (event.target === event.currentTarget) close()
    }}>
      <form className="dv-modal dv-apps-editor" data-confirm={confirming || undefined} role="dialog" aria-modal="true" aria-label={title} ref={panelRef} tabIndex={-1} onSubmit={submit}>
        <div className="dv-modal-head">
          {screen && <button type="button" className="dv-modal-close screen-back" aria-label="Back" onClick={close} disabled={busy}><CaretLeft /></button>}
          <h2 className="dv-modal-title">{title}</h2>
          {!screen && <button type="button" className="dv-modal-close" aria-label="Close" onClick={close} disabled={busy}><X size={14} /></button>}
        </div>
        {plan && <p className="dv-modal-hint">Name this Codex account so you can recognize it in RMA. The App’s own sign-in stays separate.</p>}
        {kind === 'add' && !plan && where && <p className="dv-modal-hint">Its sign-in stays on <span className="pv">{where}</span>.</p>}
        {deleting ? (
          <p className="dv-modal-hint">
            Delete <b className="pv">{account.label}</b> and its sign-in from this machine? Its chats stay in RMA for you to read, but any still running stop and they can’t be continued.
            {account.auth_kind === CHATGPT_PLAN && ' RMA’s access to its ChatGPT plan is revoked too.'}
          </p>
        ) : confirming ? (
          <p className="dv-modal-hint">
            Disconnect <b className="pv">{account.label}</b> from this machine? Its chats will need this account reconnected before they can resume.
          </p>
        ) : (
          <label className="dv-host">
            Account name
            <input ref={initialFocus} value={label} onChange={(event) => setLabel(event.target.value)} disabled={busy}
              aria-invalid={error ? true : undefined} aria-describedby={error ? errorId : undefined} />
          </label>
        )}
        {(error || !confirming) && <p className="dv-error dv-apps-editor-error" id={errorId} role="alert">{error}</p>}
        <div className="dv-actions">
          {!screen && <button type="button" className="dv-act" ref={confirming ? initialFocus : null} onClick={close} disabled={busy}>Cancel</button>}
          <button type="submit" className={`dv-act ${confirming ? 'dv-apps-danger' : 'dv-apps-primary'}`} disabled={busy || (!confirming && !label.trim())}>
            {busy ? (deleting ? 'Deleting…' : 'Saving…') : action}
          </button>
        </div>
      </form>
    </div>
  )
}
