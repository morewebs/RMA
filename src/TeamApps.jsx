import MotionFold from './MotionFold.jsx'
import PickerMenu from './PickerMenu.jsx'
import { useEffect, useId, useRef, useState } from 'react'
import { ArrowSquareOut, CaretDown, DotsThree, PencilSimple, Trash, X } from '@phosphor-icons/react'
import { HarnessMark } from './brand-marks.jsx'
import { appTag, harnessLabel } from './harness-names.js'
import { openExternal } from './platform.js'
import { seg } from './shape.js'
import { APP_METHODS, guideRows, methodName, methodsFor, safeLink, stateWords } from './cloud-teams.js'
import { useTeamAction } from './use-team.js'

const BUILT_IN = ['claude', 'codex', 'grok', 'pi', 'opencode', 'agy', 'kilo', 'muse', 'freehand']
const ACTION = { ready: 'Manage', 'signed-out': 'Sign in', missing: 'Install' }

function hostOf(url) {
  try {
    return new URL(url).host
  } catch {
    return url
  }
}

function openLink(event, url) {
  event.preventDefault()
  openExternal(url).catch(() => {})
}

// An App's state on this machine, from what the daemon reports.
function appState(app) {
  if (!app.available) return 'missing'
  return app.signed_in === false ? 'signed-out' : 'ready'
}

function GuideEditor({ guide, taken, harnesses, pending, onSave, onCancel }) {
  const id = useId()
  const apps = [...new Set([...BUILT_IN, ...(harnesses ?? []).map((row) => row.id)])]
    .filter((app) => app === guide?.app || !taken.has(app))
  const [app, setApp] = useState(guide?.app ?? apps[0] ?? 'claude')
  const [method, setMethod] = useState(guide?.method ?? methodsFor(guide?.app ?? apps[0])[0])
  const [note, setNote] = useState(guide?.note ?? '')
  const [url, setUrl] = useState(guide?.url ?? '')
  const [picking, setPicking] = useState(false)
  const methods = methodsFor(app)
  const chosen = methods.includes(method) ? method : methods[0]
  const link = url.trim()
  const badLink = link && !safeLink(link)
  const submit = (event) => {
    event.preventDefault()
    if (pending || badLink) return
    onSave({ app, method: chosen, note: note.trim(), url: link || null })
  }
  return (
    <form className="teams-guide-editor" onSubmit={submit} aria-labelledby={id + '-title'}>
      <h4 id={id + '-title'}>{guide ? `How the team signs in to ${harnessLabel(app, harnesses)}` : 'Add an App'}</h4>
      {!guide && (
        <div className="teams-editor-field">
          <span className="teams-label" id={id + '-app'}>App</span>
          <span className="teams-menu-anchor">
            <button type="button" className="teams-btn teams-app-pick" aria-haspopup="listbox" data-picker="team-app" aria-expanded={picking}
              aria-labelledby={id + '-app'} onClick={() => setPicking((open) => !open)}>
              <HarnessMark harness={app} size={16} />{harnessLabel(app, harnesses)}<CaretDown size={12} weight="bold" aria-hidden="true" />
            </button>
            {picking && (
              <PickerMenu label="App" searchPlaceholder="Search Apps" portal selectedId={app}
                items={apps.map((each) => ({ id: each, name: harnessLabel(each, harnesses), tag: appTag(each) }))}
                renderIcon={(item) => <HarnessMark harness={item.id} size={16} />}
                onClose={() => setPicking(false)} onChoose={(next) => { setApp(next); setPicking(false) }} />
            )}
          </span>
        </div>
      )}
      <fieldset className="teams-methods">
        <legend className="teams-label">How people get access</legend>
        {methods.map((option) => (
          <label key={option}>
            <input type="radio" name={id + '-method'} checked={option === chosen} onChange={() => setMethod(option)} />
            <span><strong>{APP_METHODS[option].name}</strong><small>{APP_METHODS[option].hint}</small></span>
          </label>
        ))}
      </fieldset>
      <label className="teams-editor-field">
        <span className="teams-label">Note for the team</span>
        <textarea className="teams-field" rows={2} maxLength={280} value={note} placeholder="Ask in #it-help for a seat, then sign in with your work email."
          onChange={(event) => setNote(event.target.value)} />
        <small className="teams-counter">{note.length}/280</small>
      </label>
      <label className="teams-editor-field">
        <span className="teams-label">Link</span>
        <input className="teams-field" type="url" inputMode="url" value={url} placeholder="https://" spellCheck={false}
          aria-invalid={badLink || undefined} onChange={(event) => setUrl(event.target.value)} />
        {badLink && <small className="is-problem">Use an https:// link.</small>}
      </label>
      <p className="teams-editor-safe">Never paste a key or password here. Everyone on the team can read this.</p>
      <div className="teams-editor-actions">
        <button type="submit" className="teams-btn is-primary" disabled={pending || badLink}>{pending ? 'Saving...' : 'Save'}</button>
        <button type="button" className="teams-btn is-quiet" onClick={onCancel}>Cancel</button>
      </div>
    </form>
  )
}

export default function TeamApps({ detail, path, request, refresh, reload, harnesses, renderApps, askAdd = false, onAsked }) {
  const id = useId()
  const manager = detail.role === 'owner' || detail.role === 'admin'
  const guides = Array.isArray(detail.apps) ? detail.apps : []
  const rows = guideRows(guides, harnesses)
  // This machine's Apps, when the host can say which it has.
  const machine = renderApps && Array.isArray(harnesses) ? harnesses.filter((app) => app?.id) : []
  const [editing, setEditing] = useState(null)
  const [armed, setArmed] = useState(null)
  const [menu, setMenu] = useState(null)
  const [focus, setFocus] = useState(null)
  const mine = useRef(null)
  const opener = useRef(null)
  const { pending, notice, setNotice, run } = useTeamAction(path, { refresh, reload })
  const [team, setTeam] = useState(path)
  if (team !== path) {
    setTeam(path)
    setEditing(null)
    setArmed(null)
    setMenu(null)
  }
  // The setup checklist asks for the Add App form.
  useEffect(() => {
    if (!askAdd) return
    if (manager) setEditing('new')
    onAsked?.()
  }, [askAdd, manager, onAsked])
  const save = (guide) => run('guide', () => request('PUT', path + '/apps/' + seg(guide.app), { ...guide, recommended: true }), {
    at: 'guides',
    done: () => {
      setEditing(null)
      return `Saved how the team signs in to ${harnessLabel(guide.app, harnesses)}.`
    },
  })
  const remove = (app) => run('remove:' + app, () => request('DELETE', path + '/apps/' + seg(app)), {
    at: 'guides',
    done: () => `Removed ${harnessLabel(app, harnesses)} from the team’s Apps.`,
  }).finally(() => setArmed(null))
  const select = (app) => setFocus({ app, nonce: Date.now() })
  const setUp = (app) => {
    select(app)
    const still = matchMedia('(prefers-reduced-motion: reduce)').matches || document.documentElement.dataset.reduceMotion
    requestAnimationFrame(() => mine.current?.scrollIntoView({ behavior: still ? 'auto' : 'smooth', block: 'start' }))
  }
  const editor = editing && (
    <GuideEditor key={editing === 'new' ? 'new' : editing.app} guide={editing === 'new' ? null : editing}
      taken={new Set(guides.map((row) => row.app))} harnesses={harnesses} pending={pending === 'guide'}
      onSave={save} onCancel={() => setEditing(null)} />
  )

  return (
    <div className="teams-apps-tab">
      <section aria-labelledby={id + '-guides'}>
        <div className="teams-section-head">
          <div>
            <h3 id={id + '-guides'}>How <span className="pv">{detail.name}</span> signs in</h3>
            <p>Sign-ins stay on each person’s machine. RMA never shares one person’s sign-in with the team.</p>
          </div>
        </div>
        {manager && <MotionFold open={editing === 'new'}>{editing === 'new' && editor}</MotionFold>}
        <MotionFold open={notice?.at === 'guides'}>
          {notice?.at === 'guides' && (
            <p className={notice.problem ? 'teams-notice is-problem' : 'teams-notice'} role="status">
              <span>{notice.text}</span>
              <button type="button" className="teams-notice-close" aria-label="Dismiss" onClick={() => setNotice(null)}><X size={13} aria-hidden="true" /></button>
            </p>
          )}
        </MotionFold>
        {rows.length === 0 ? (
          <div className="teams-empty">
            <p>
              {manager
                ? 'Tell the team which Apps you use and how people get access: a company plan, a key, a gateway, Bedrock or Vertex.'
                : 'Your team hasn’t said how to sign in to Apps yet. Use your own accounts below.'}
            </p>
          </div>
        ) : (
          <ul className="teams-guides">
            {rows.map((row) => {
              const link = safeLink(row.url)
              const name = harnessLabel(row.app, harnesses)
              const known = row.state !== 'unknown'
              if (editing?.app === row.app) return <li key={row.app} className="teams-guide is-editing">{editor}</li>
              return (
                <li key={row.app} className="teams-guide">
                  <div className="teams-guide-top">
                    <span className="teams-guide-mark"><HarnessMark harness={row.app} size={20} /></span>
                    <div className="teams-guide-name">
                      <strong>{name}</strong>
                      <span className="teams-guide-method">{methodName(row.method)}</span>
                    </div>
                    {manager && (
                      <span className="teams-menu-anchor">
                        <button type="button" className="teams-icon-btn" aria-haspopup="menu" aria-expanded={menu === row.app} data-picker="guide-actions"
                          aria-label={`Actions for ${name}`} title="Actions" onClick={(event) => {
                            opener.current = event.currentTarget
                            setMenu((open) => open === row.app ? null : row.app)
                          }}>
                          <DotsThree size={18} weight="bold" aria-hidden="true" />
                        </button>
                        {menu === row.app && (
                          <PickerMenu label={`Actions for ${name}`} presentation="actions" hideSearch portal align="right" opener={opener.current}
                            items={[{ id: 'edit', name: 'Edit', icon: PencilSimple }, { id: 'remove', name: 'Remove from team', icon: Trash, tone: 'danger' }]}
                            renderIcon={({ icon: Icon }) => <Icon size={16} aria-hidden="true" />}
                            onClose={() => setMenu(null)} onChoose={(action) => {
                              setMenu(null)
                              if (action === 'edit') setEditing(row)
                              else setArmed(row.app)
                            }} />
                        )}
                      </span>
                    )}
                  </div>
                  {row.note && <p className="teams-guide-note pv">{row.note}</p>}
                  {link && (
                    <a className="teams-guide-link" href={link} target="_blank" rel="noreferrer" onClick={(event) => openLink(event, link)}>
                      <ArrowSquareOut size={13} aria-hidden="true" /><span className="pv">{hostOf(link)}</span>
                    </a>
                  )}
                  {(known || armed === row.app) && (
                    <div className="teams-guide-foot">
                      {armed === row.app ? (
                        <span className="teams-confirm">
                          <button type="button" className="teams-btn is-danger" disabled={Boolean(pending)} onClick={() => remove(row.app)}>Remove</button>
                          <button type="button" className="teams-btn is-quiet" onClick={() => setArmed(null)}>Cancel</button>
                        </span>
                      ) : (
                        <>
                          <span className="teams-state" data-state={row.state}>{stateWords(row.state)}</span>
                          {renderApps && (
                            <button type="button" className={row.state === 'ready' ? 'teams-btn is-quiet' : 'teams-btn'} onClick={() => setUp(row.app)}>
                              {ACTION[row.state]}
                            </button>
                          )}
                        </>
                      )}
                    </div>
                  )}
                </li>
              )
            })}
          </ul>
        )}
      </section>

      <section className="teams-mine" ref={mine} aria-labelledby={id + '-mine'}>
        <div className="teams-section-head">
          <div>
            <h3 id={id + '-mine'}>Your Apps</h3>
            <p>Every App, its sign-in, extra accounts, keys and endpoints, on the machine you choose.</p>
          </div>
        </div>
        {machine.length > 0 && (
          <div className="teams-app-strip" role="group" aria-label="Choose an App">
            {machine.map((app) => {
              const state = appState(app)
              return (
                <button key={app.id} type="button" className="teams-app-chip" aria-pressed={focus?.app === app.id}
                  title={stateWords(state)} onClick={() => select(app.id)}>
                  <HarnessMark harness={app.id} size={16} />
                  <span>{harnessLabel(app.id, harnesses)}</span>
                  <span className="teams-dot" data-state={state} aria-label={stateWords(state)} />
                </button>
              )
            })}
          </div>
        )}
        {renderApps
          ? <div className="teams-mine-manager">{renderApps({ appId: focus?.app ?? null, nonce: focus?.nonce ?? 0 })}</div>
          : <p className="teams-empty">Open RMA on your computer to sign in to Apps. Your sign-ins stay on that machine.</p>}
      </section>
    </div>
  )
}
