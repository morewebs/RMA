import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from 'react'
import { ArrowDown, ArrowSquareOut, ArrowUp, CaretLeft, CaretRight, Cube, Desktop, DotsSixVertical, DotsThree, HardDrives, PencilSimple, Plus, SignIn, SignOut, Trash, User, Warning, X } from '@phosphor-icons/react'
import { usePhoneLayout } from './phone-layout.js'
import { ManagerUsage, RowLimits, UsagePlan, UsageRefresh, limitsFitRow } from './UsageDetails.jsx'
import { accountUsage, troubleNote, usageTrouble } from './app-usage.js'
import PickerMenu from './PickerMenu.jsx'
import { useDialog } from './dialog-focus.js'
import { errorCopy } from './error-copy.js'
import { useAppAccounts } from './use-app-accounts.js'
import { useBack } from './use-back.js'
import {
  CHATGPT_PLAN, CHATGPT_USAGE_URL, OWN_SIGN_IN, accountFieldError, addAccountItems, addButton, arrangeAccounts, createNamedAppAccount, moveAccount, nextAccountName, settleNewAccount,
} from './app-accounts.js'
import { planAccountName } from './models/connections.js'
import { useAnchoredPicker } from './use-anchored-picker.js'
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

/**
 * Everything an App can run on, in one list with one Add: its main account, the
 * accounts added to it, the providers in its own files and the servers it can
 * use. `heading` stands for "Runs on" on a page that names the App itself.
 *
 * `here` says that this window runs on the machine, and `methods` are its Codex
 * sign-ins. `servers` are rows from `serverRows`, opened with `onOpenServer`,
 * and `onAddServer` is there where one can be added. `providers` is what an App
 * with providers brings: `count` (null until they are read), `items` for Add,
 * `add(id)`, and `place`, which takes the element its rows go in. `onChecked`
 * reads the row again after the App was asked about itself once more.
 */
export default function AppAccounts({
  row, deviceId, apiFor, onSignIn, revision, usage, keysHere = true, machineName = null, heading = null, known = null,
  here = false, methods = null, servers = [], onOpenServer = null, onAddServer = null, providers = null,
  onChecked = null,
}) {
  const managed = row.accounts?.supported === true
  const { accounts: saved, actions, error: loadError, loading, refresh } = useAppAccounts(apiFor, deviceId, managed ? row.id : null, {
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
  const reconnect = usesKeys ? 'Change key' : 'Sign in again'
  const menus = useAnchoredPicker('app-add')
  const [adding, setAdding] = useState(false)
  // The account Add has just made, until its first sign-in has ended.
  const fresh = useRef(null)
  // The one whose name is being typed on its row.
  const [naming, setNaming] = useState(null)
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
    const next = (wanted.id && listRef.current?.querySelector(`[data-account="${CSS.escape(wanted.id)}"] [data-picker]`)) || addRef.current
    // Add rests while the list is read again.
    if (next?.disabled) return
    refocus.current = null
    if (!wanted.idle || document.activeElement === document.body) next?.focus()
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
    draggable: naming !== account.id,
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
    let warning
    if (editor.kind === 'delete') {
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
  }

  const addAccount = async (method) => {
    if (adding) return
    setAdding(true)
    setAccountWarning(null)
    try {
      const api = apiFor(deviceId)
      const plan = method === CHATGPT_PLAN
      const account = await createNamedAppAccount(api, row.id, plan ? planAccountName(saved) : nextAccountName(saved, row.name))
      if (!mounted.current) return
      fresh.current = { id: account.id, revision }
      onSignIn(plan ? { ...account, auth_kind: CHATGPT_PLAN } : account, { newAccount: true, method })
    } catch (err) {
      if (mounted.current) setAccountWarning(accountFieldError(err))
    } finally {
      if (mounted.current) setAdding(false)
    }
  }

  // Its sign-in has ended. One that worked can be named on its row; one that
  // was given up is taken away again.
  useEffect(() => {
    const made = fresh.current
    if (!made || made.revision === revision) return
    fresh.current = null
    settleNewAccount(apiFor(deviceId), row.id, made.id).then(({ ready }) => {
      if (!mounted.current) return
      if (ready) setNaming(made.id)
      else refocus.current = { after: made.id, idle: true }
      refresh()
    }).catch(() => {})
    // Asked once, when the sign-in window has closed.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [revision])

  const rename = async (account, label) => {
    setNaming(null)
    const name = label?.trim()
    if (!name || name === account.label) return
    try {
      await apiFor(deviceId).updateAppAccount(row.id, account.id, { label: name })
    } catch (err) {
      if (mounted.current) setAccountWarning(`The name was not saved. ${accountFieldError(err)}`)
    }
    if (mounted.current) refresh()
  }

  const items = [
    ...(providers?.items ?? []),
    ...addAccountItems(row, { support, methods, here, keysHere, server: Boolean(onAddServer) && !providers }),
  ].map((item) => (providers ? { ...item, group: item.group ?? 'Sign in' } : item))
  const add = (id) => {
    menus.close()
    if (id === 'server' || id === 'find') onAddServer()
    else if (id === 'account' || id.startsWith('account:')) void addAccount(id.split(':')[1])
    else providers.add(id)
  }
  // Until the App has said what it can do, Add would only know the servers.
  const pending = support.check === 'pending'
  const held = pending || adding || loading || (managed && Boolean(loadError))
  const button = addButton(row, items, { pending })
  const trigger = menus.trigger('add')
  // Its providers say who is signed in, so a line for the main account would
  // only repeat them, unless there is another account to tell it from.
  const showMain = !providers?.count || accounts.length > 0 || !row.ready

  return (
    <section className="dv-apps-accounts" aria-label={`${row.name} accounts`}>
      <div className="dv-apps-account-head">
        {heading ?? <h4>Runs on</h4>}
        {usage && <UsageRefresh usage={usage} app={row.id} className="dv-apps-icon-button" />}
        {(items.length > 0 || pending) && (
          <button
            type="button"
            ref={addRef}
            className="dv-act"
            aria-label={button.label}
            title={pending ? button.label : undefined}
            disabled={held}
            {...(items.length === 1 ? { onClick: () => add(items[0].id) } : trigger)}
          >
            <Plus size={15} weight="bold" aria-hidden="true" />{button.text}
          </button>
        )}
        {menus.isOpen('add') && (
          <PickerMenu label={`Add to ${row.name}`} searchPlaceholder="Search" items={items} groups={providers ? [] : null}
            hideSearch={items.length < 9} onChoose={add} {...menus.menu} />
        )}
      </div>
      {!canConnect && <p className="dv-apps-account-help">
        {row.name} accounts use a key, and keys never travel between computers. Add or change them in RMA on {machineName ? <span className="pv">{machineName}</span> : 'the computer that runs the App'}.
      </p>}
      <ul className="dv-apps-account-list" ref={listRef}>
        {showMain && <AccountRow label={OWN_SIGN_IN} status={row.signedOut && !row.usingApiKey ? 'Signed out' : row.usingApiKey ? 'Using API key' : null} ready={row.ready} existing
          usage={!row.usingApiKey && usage} app={row.id}>
          {(row.canSignIn || (row.chatGptSignIn && row.usingApiKey)) && <button type="button" className="dv-act" onClick={() => onSignIn(null)}>Sign in</button>}
        </AccountRow>}
        {providers && <li className="run-providers" ref={providers.place} />}
        {accounts.map((account, index) => {
          const ready = account.status === 'ready'
          return (
            <AccountRow key={account.id} label={account.label} status={ready ? null : 'Signed out'} ready={ready}
              naming={naming === account.id} onName={(label) => rename(account, label)}
              usage={support.usage && usage} app={row.id} accountId={account.id} authKind={account.auth_kind}
              drag={drag(account, index)} movable={canDrag} dragging={dragId === account.id}
              drop={dropLine === index ? 'before' : dropLine === accounts.length && index === accounts.length - 1 ? 'after' : undefined}>
              {!ready && canConnect && <button type="button" className="dv-act" onClick={() => onSignIn(account)}>{usesKeys ? 'Add key' : 'Sign in'}</button>}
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
                    ...(account.auth_kind === CHATGPT_PLAN && ready && onOpenServer ? [{ id: 'models', name: 'Models', icon: Cube }] : []),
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
                    else if (kind === 'rename') setNaming(account.id)
                    else if (kind === 'models') onOpenServer(account.id)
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
        {servers.map((server) => <ServerRow key={server.id} server={server} onOpen={() => onOpenServer(server.id)} />)}
      </ul>
      <p className="dv-apps-account-moved" role="status">{moved}</p>
      {loading && <p className="dv-apps-account-status" role="status">Loading accounts…</p>}
      {accountWarning && <p className="dv-apps-account-help" role="status">{accountWarning}</p>}
      {support.check === 'unanswered' && <SilentApp name={row.name} api={here ? apiFor(deviceId) : null} onChecked={onChecked} />}
      {loadError && (
        <div className="dv-apps-account-error">
          <p className="dv-error" role="alert">{errorCopy(loadError)}</p>
          <button type="button" className="dv-act" onClick={refresh}>Retry</button>
        </div>
      )}
      {editor && <AccountEditor editor={editor} appName={row.name} onSave={save} onClose={() => setEditor(null)} />}
    </section>
  )
}

/** The App did not answer RMA. `api` is there where it can be asked again. */
function SilentApp({ name, api, onChecked }) {
  const [asking, setAsking] = useState(false)
  const [failed, setFailed] = useState(null)
  const ask = async () => {
    setAsking(true)
    setFailed(null)
    try {
      await api.checkApps()
      onChecked?.()
    } catch (err) {
      setFailed(errorCopy(err))
    } finally {
      setAsking(false)
    }
  }
  return (
    <div className="dv-apps-silent">
      <p className="dv-apps-account-help" role="status">{failed ?? `${name} didn’t answer RMA’s check, so signing in may not work.`}</p>
      {api && <button type="button" className="dv-act" disabled={asking} onClick={ask}>{asking ? 'Checking…' : 'Try again'}</button>}
    </div>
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

/** A server the App can use. The whole line opens it. */
function ServerRow({ server, onOpen }) {
  return (
    <li className="run-server">
      <button type="button" className="as-row as-row-link" data-server={server.id} onClick={onOpen}>
        <span className="dv-apps-account-icon" aria-hidden="true"><HardDrives size={17} /></span>
        <span className="dv-apps-account-name">
          <span className="pv">{server.name}</span>
          <span className="dv-apps-account-meta"><span className="pv">{server.detail}</span></span>
        </span>
        <span className="as-value" data-tone={server.status.tone}>
          {server.status.tone === 'warn' && <Warning size={14} weight="fill" aria-hidden="true" />}{server.status.text}
        </span>
        <CaretRight size={13} aria-hidden="true" />
      </button>
    </li>
  )
}

/** The name of an account, typed where it stands. Leaving it keeps what is there. */
function NameField({ label, onDone }) {
  const [text, setText] = useState(label)
  const field = useRef(null)
  const done = useRef(false)
  useEffect(() => {
    field.current?.focus()
    field.current?.select()
  }, [])
  const finish = (name) => {
    if (done.current) return
    done.current = true
    onDone(name)
  }
  return <input ref={field} className="dv-as-input run-name" aria-label="Account name" value={text} spellCheck={false} autoComplete="off"
    onChange={({ target }) => setText(target.value)} onBlur={() => finish(text)}
    onKeyDown={(event) => {
      if (event.key !== 'Enter' && event.key !== 'Escape') return
      event.preventDefault()
      event.stopPropagation()
      finish(event.key === 'Enter' ? text : null)
    }} />
}

function AccountRow({ label, status, ready, existing, children, usage, app, accountId, authKind, drag, movable, dragging, drop, naming, onName }) {
  const isPlan = authKind === CHATGPT_PLAN
  const account = usage ? accountUsage(usage.accounts, app, accountId) : null
  // A plan has limits here only where the machine reads them.
  const showUsage = ready && usage && (!isPlan || account?.windows.length > 0)
  const fits = limitsFitRow(account)
  // On the line under the name from the start, so the answer moves nothing.
  const missing = showUsage && fits && !account?.windows.length && account?.credits == null
    ? usage.loading ? 'Checking limits…' : usage.failed ? 'Couldn’t reach this computer' : usageTrouble(account, usage.now) ?? 'Limits unavailable'
    : null
  const trouble = showUsage && account?.windows.length > 0 && fits ? troubleNote(account, usage.now) : null
  return (
    <li className="dv-apps-account-row" data-account={accountId} data-movable={movable || undefined}
      data-dragging={dragging || undefined} data-drop={drop} {...drag}>
      <span className="dv-apps-account-icon" aria-hidden="true">
        {existing ? <Desktop size={17} /> : <User size={17} />}
        {movable && <DotsSixVertical className="dv-apps-account-grip" size={17} weight="bold" />}
      </span>
      <div className="dv-apps-account-name">
        {naming ? <NameField label={label} onDone={onName} /> : <span className={existing ? undefined : 'pv'}>{label}</span>}
        {(status || isPlan || showUsage) && <div className="dv-apps-account-meta">
          {status && <span className="dv-apps-account-status">{status}</span>}
          {isPlan && <span>ChatGPT plan</span>}
          {showUsage && <UsagePlan account={account} />}
          {missing && <span>{missing}</span>}
          {trouble && <span>{trouble}</span>}
        </div>}
      </div>
      {showUsage && fits && <RowLimits usage={usage} account={account} />}
      <div className="dv-apps-account-controls">{children}</div>
      {showUsage && !fits && <ManagerUsage usage={usage} app={app} accountId={accountId} />}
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
