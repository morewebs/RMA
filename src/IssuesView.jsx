// One project's issues and pull requests. The page names its project, keeps
// the last one, and starts chats in that project's folder.

import { PanelSkeleton } from './web/ConsoleSkeleton.jsx'
import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react'
import {
  ArrowSquareOut,
  ArrowsClockwise,
  CaretDown,
  CaretRight,
  ChatCircleText,
  CheckCircle,
  Clock,
  FolderSimple,
  MagnifyingGlass,
  PaperPlaneTilt,
  Tag,
  WarningCircle,
  X,
  XCircle,
} from '@phosphor-icons/react'
import PickerMenu from './PickerMenu.jsx'
import { webLinkTarget } from './platform.js'
import { errorCopy } from './error-copy.js'
import {
  ISSUE_SOURCES,
  ISSUE_STATES,
  ISSUE_TABS,
  collectLabels,
  ISSUE_LIMIT,
  createGithubClient,
  filterIssues,
  formatIssueChatPrompt,
  formatReviewCommentsPrompt,
  openComments,
  githubNotice,
  githubSaid,
  safeExternalUrl,
  summarizeChecks,
} from './issues.js'
import { defaultIssueProject, issueProjects, readIssueProject, rememberIssueProject } from './issues-project.js'
import { machinePickerItems } from './cloud.js'
import { useConsole } from './state/console.jsx'
import { PhoneAction } from './phone/PhoneHeader.jsx'
import './overhaul-panels.css'
import MotionFold from './MotionFold.jsx'

const NO_LIST = { status: 'loading', items: [] }

/** The projects of the account's other machines that are online, for Cloud. */
function useMachineProjects(on) {
  const { apiFor, devices, thisDevice } = useConsole()
  const machines = useMemo(
    () => (on ? machinePickerItems(devices, thisDevice, { phone: true }) : []),
    [on, devices, thisDevice],
  )
  const online = machines.filter((machine) => machine.online)
  const ids = online.map((machine) => machine.id).join('\n')
  const [read, setRead] = useState({})
  useEffect(() => {
    let stopped = false
    for (const id of ids ? ids.split('\n') : []) {
      apiFor(id).projects().then(
        (rows) => { if (!stopped) setRead((all) => ({ ...all, [id]: rows ?? [] })) },
        () => { if (!stopped) setRead((all) => ({ ...all, [id]: all[id] ?? null })) },
      )
    }
    return () => { stopped = true }
  }, [apiFor, ids])
  return {
    sources: online.map(({ id, name }) => ({ machine: id, name, projects: read[id] ?? [] })),
    answered: online.every(({ id }) => id in read),
    away: machines.filter((machine) => !machine.online || read[machine.id] === null).map(({ name }) => name),
  }
}

/**
 * `machine` is the one machine a phone or web page shows, null for this
 * computer; `everyMachine` adds the account's other machines (Cloud).
 */
export default function IssuesView({
  machine = null,
  everyMachine = false,
  onStartChat,
  onAddProject = null,
}) {
  const { api, apiFor, connection, devices, projects, projectsAnswered, sessions, thisDevice } = useConsole()
  const others = useMachineProjects(everyMachine)
  const choices = useMemo(() => {
    const name = machine ? (devices ?? []).find((device) => device.id === machine)?.name ?? 'that machine' : 'this computer'
    return issueProjects([{ machine, name, projects }, ...others.sources])
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [machine, devices, projects, JSON.stringify(others.sources)])
  const scope = everyMachine ? 'all' : machine ?? 'here'
  const [picked, setPicked] = useState(() => readIssueProject(globalThis.localStorage, scope))
  const answered = projectsAnswered && others.answered
  // A remembered project on a machine that has not answered is waited for.
  const project = choices.find((choice) => choice.key === picked)
    ?? (answered ? defaultIssueProject(choices, sessions, thisDevice) : null)
  const [projectMenu, setProjectMenu] = useState(null)
  const projectBtnRef = useRef(null)
  const noticeId = useId()
  const cwd = project?.folder ?? null
  const projectApi = project && project.machine !== machine ? apiFor(project.machine) : api
  const client = useMemo(() => createGithubClient({ api: projectApi }), [api, project?.machine])
  const online = connection?.state === 'connected'

  const [tab, setTab] = useState('issues')
  const [stateFilter, setStateFilter] = useState('open')
  const [labelFilter, setLabelFilter] = useState('all')
  const [sourceFilter, setSourceFilter] = useState('all')
  const [query, setQuery] = useState('')
  const [labelMenuOpen, setLabelMenuOpen] = useState(false)
  const labelBtnRef = useRef(null)

  // Both lists for one project and state. An answer for a project the page
  // has left is dropped, never shown under the new name.
  const wanted = project ? `${project.key}\n${stateFilter}` : null
  const [lists, setLists] = useState({ of: null, issues: NO_LIST, prs: NO_LIST })
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState(null)
  const [expandedPrId, setExpandedPrId] = useState(null)
  const [prLoadingId, setPrLoadingId] = useState(null)
  // What a pull request's button found: nothing to fix, nothing to answer.
  const [rowNote, setRowNote] = useState(null)
  const run = useRef(0)

  const refresh = useCallback(async () => {
    const mine = ++run.current
    if (!wanted || !online) return setLoading(false)
    setLoading(true)
    setError(null)
    setRowNote(null)
    const [issues, prs] = await Promise.all([
      client.listIssues({ cwd, state: stateFilter }),
      client.listPrs({ cwd, state: stateFilter }),
    ])
    if (run.current !== mine) return
    setLists({ of: wanted, issues, prs })
    setLoading(false)
  }, [client, cwd, stateFilter, wanted, online])
  useEffect(() => {
    void refresh()
    return () => { run.current += 1 }
  }, [refresh])

  const shown = lists.of === wanted ? lists : { issues: NO_LIST, prs: NO_LIST }
  const { issues: { items: issues }, prs: { items: prs } } = shown
  const list = shown[tab]
  const activeItems = list.items
  const allLabels = useMemo(() => collectLabels(activeItems), [activeItems])
  const hasLinear = useMemo(() => issues.some((item) => item.source === 'linear'), [issues])

  const chooseProject = (key) => {
    setProjectMenu(false)
    projectBtnRef.current?.focus()
    setPicked(key)
    rememberIssueProject(globalThis.localStorage, scope, key)
    setLabelFilter('all')
    setSourceFilter('all')
    setQuery('')
    setExpandedPrId(null)
  }

  const labelPickerItems = useMemo(
    () => [
      { id: 'all', name: 'All labels' },
      ...allLabels.map((lbl) => ({ id: lbl, name: lbl })),
    ],
    [allLabels],
  )

  const visible = useMemo(
    () =>
      filterIssues(activeItems, {
        state: stateFilter,
        label: labelFilter,
        source: tab === 'issues' ? sourceFilter : 'all',
        query,
      }),
    [activeItems, stateFilter, labelFilter, sourceFilter, query, tab],
  )

  // Checks and comments are read once per list, by the fold or by a button.
  const readPr = async (pr, part) => {
    if (pr[`${part}Read`]) return pr[part]
    const res = part === 'checks'
      ? await client.getPrChecks(pr.number, { cwd })
      : await client.getPrComments(pr.number, { cwd })
    if (res.status !== 'ready') throw res.error ?? new Error('GitHub gave no answer')
    setLists((all) => all.of !== wanted ? all : {
      ...all,
      prs: {
        ...all.prs,
        items: all.prs.items.map((item) => item.id !== pr.id ? item : {
          ...item,
          [part]: res.items,
          [`${part}Read`]: true,
          ...(part === 'checks' ? { checksSummary: summarizeChecks(res.items) } : {}),
        }),
      },
    })
    return res.items
  }

  const handleTogglePr = async (pr) => {
    if (expandedPrId === pr.id) return setExpandedPrId(null)
    setExpandedPrId(pr.id)
    if (!pr.number) return
    setPrLoadingId(pr.id)
    setError(null)
    try {
      await Promise.all([readPr(pr, 'checks'), readPr(pr, 'comments')])
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setPrLoadingId((id) => (id === pr.id ? null : id))
    }
  }

  const startChat = (prompt) =>
    onStartChat(prompt, { project: { id: project.id, folder: project.folder, machine: project.machine } })

  // The two pull request buttons read first: a chat about nothing is not started.
  const startFromPr = async (pr, part) => {
    const asked = run.current
    setError(null)
    setRowNote({ id: pr.id, part, busy: true })
    try {
      const found = await readPr(pr, part)
      const work = part === 'checks' ? found.filter((check) => check.status === 'failing') : openComments(found)
      const row = { ...pr, [part]: found }
      const prompt = !work.length ? null
        : part === 'checks' ? await client.getChecksPrompt(row, { cwd }) : formatReviewCommentsPrompt(row)
      if (run.current !== asked) return
      if (prompt) {
        setRowNote(null)
        return startChat(prompt)
      }
      setRowNote({ id: pr.id, part, text: part === 'checks' ? 'No failing checks' : found.length ? 'All comments are resolved' : 'No review comments' })
    } catch (err) {
      if (run.current !== asked) return
      setRowNote(null)
      setError(errorCopy(err))
    }
  }

  const hasFilters =
    labelFilter !== 'all' || sourceFilter !== 'all' || Boolean(query.trim())

  const where = project?.machine ?? null
  const machineName = project?.machineName ?? 'this computer'
  const severalMachines = new Set(choices.map((choice) => choice.machine)).size > 1
  const noun = tab === 'issues' ? 'issues' : 'pull requests'
  const kind = connection?.state === 'error' ? 'offline' : list.status
  const notice = kind === 'offline' || (project && !['ready', 'loading'].includes(kind))
    ? githubNotice(kind, {
        project: project?.name, folder: project?.folder, machine: machineName,
        detail: list.error ? githubSaid(list.error) ?? errorCopy(list.error) : '',
      })
    : null
  const openProjectMenu = () => setProjectMenu(true)
  const STEPS = {
    check: () => (
      <button key="check" type="button" className="op-btn op-btn--sm" onClick={refresh} disabled={loading || !online}>
        {loading ? 'Checking...' : 'Check again'}
      </button>
    ),
    choose: () => choices.length > 1 && (
      <button key="choose" type="button" className="op-btn op-btn--sm" onClick={openProjectMenu}>Choose another project</button>
    ),
    prs: () => (
      <button key="prs" type="button" className="op-btn op-btn--sm" onClick={() => setTab('prs')}>Show pull requests</button>
    ),
  }
  const awayNote = others.away.length
    ? `${others.away.join(', ')} ${others.away.length > 1 ? 'are' : 'is'} offline, so ${others.away.length > 1 ? 'their' : 'its'} projects are not listed.`
    : null

  return (
    <div className="op-page">
      <div className="op-wrap">
        <PhoneAction icon={ArrowsClockwise} label="Refresh" onClick={refresh} disabled={loading || !project || !online} />
        <header className="op-head">
          <div>
            <h1 data-page-head="">Issues &amp; pull requests</h1>
            <div className="op-picker-anchor op-project">
              <button
                ref={projectBtnRef}
                type="button"
                className="op-btn op-project-btn"
                aria-haspopup="listbox"
                aria-expanded={Boolean(projectMenu)}
                aria-label={project ? `Project: ${project.name}` : 'Choose a project'}
                data-picker="issues-project"
                title={project?.folder}
                disabled={!choices.length}
                onClick={() => setProjectMenu((open) => !open)}
              >
                <FolderSimple size={16} aria-hidden="true" />
                <span className="pv">{project?.name ?? (answered ? 'No projects' : 'Loading projects')}</span>
                {where && everyMachine && <span className="op-project-machine pv">{machineName}</span>}
                <CaretDown size={11} aria-hidden="true" />
              </button>
              {projectMenu && (
                <PickerMenu
                  label="project"
                  searchPlaceholder="Search projects..."
                  items={choices.map((choice) => ({
                    id: choice.key, name: choice.name, veiled: true, folder: choice.folder,
                    searchText: choice.folder, ...(severalMachines ? { group: choice.machine ? choice.machineName : 'This computer' } : {}),
                  }))}
                  groups={severalMachines ? [] : null}
                  selectedId={project?.key}
                  opener={projectBtnRef.current}
                  renderSubline={(item) => <span className="nc-item-sub pv">{item.folder}</span>}
                  note={awayNote}
                  hideSearch={choices.length < 6}
                  wide
                  onChoose={chooseProject}
                  onClose={() => setProjectMenu(false)}
                />
              )}
            </div>
          </div>
          <button
            type="button"
            className="op-btn op-btn--sm"
            data-page-head=""
            onClick={refresh}
            disabled={loading || !project || !online}
          >
            <ArrowsClockwise size={13} aria-hidden="true" />
            Refresh
          </button>
        </header>

        <div className="op-tabs" role="group" aria-label="Tracker sections">
          {ISSUE_TABS.map((entry) => {
            const count = shown[entry.id].items.length
            const active = tab === entry.id
            return (
              <button
                key={entry.id}
                type="button"
                aria-pressed={active}
                className={`op-tab${active ? ' is-on' : ''}`}
                onClick={() => {
                  setTab(entry.id)
                  setLabelFilter('all')
                  setLabelMenuOpen(false)
                }}
              >
                <span>{entry.label}</span>
                {count > 0 && <span className="op-tab-count">{count >= ISSUE_LIMIT ? `${ISSUE_LIMIT}+` : count}</span>}
              </button>
            )
          })}
        </div>

        {error && (
          <p className="op-error" role="alert">
            {error}
          </p>
        )}

        {project && !notice && (
          <div className="op-toolbar">
            <label className="op-search">
              <MagnifyingGlass size={16} aria-hidden="true" />
              <input
                type="text"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Escape') {
                    e.preventDefault()
                    if (query) setQuery('')
                    else e.currentTarget.blur()
                  }
                }}
                placeholder={tab === 'issues' ? 'Search issues...' : 'Search pull requests...'}
                aria-label={tab === 'issues' ? 'Search issues' : 'Search pull requests'}
                spellCheck={false}
              />
              {query && (
                <button
                  type="button"
                  className="op-search-clear"
                  onClick={() => setQuery('')}
                  aria-label="Clear search"
                >
                  <X size={14} weight="bold" aria-hidden="true" />
                </button>
              )}
            </label>

            <div className="op-pills" role="group" aria-label="Filter by state">
              {ISSUE_STATES.map((entry) => (
                <button
                  key={entry.id}
                  type="button"
                  className={`op-pill${stateFilter === entry.id ? ' is-on' : ''}`}
                  aria-pressed={stateFilter === entry.id}
                  onClick={() => setStateFilter(entry.id)}
                >
                  {entry.label}
                </button>
              ))}
            </div>

            {tab === 'issues' && hasLinear && (
              <div className="op-pills" role="group" aria-label="Filter by source">
                {ISSUE_SOURCES.map((entry) => (
                  <button
                    key={entry.id}
                    type="button"
                    className={`op-pill${sourceFilter === entry.id ? ' is-on' : ''}`}
                    aria-pressed={sourceFilter === entry.id}
                    onClick={() => setSourceFilter(entry.id)}
                  >
                    {entry.label}
                  </button>
                ))}
              </div>
            )}

            {allLabels.length > 0 && (
              <div className="op-picker-anchor">
                <button
                  ref={labelBtnRef}
                  type="button"
                  className={`op-btn op-btn--sm${labelFilter !== 'all' ? ' is-on' : ''}`}
                  aria-haspopup="listbox"
                  aria-expanded={labelMenuOpen}
                  data-picker="issue-label"
                  onClick={() => setLabelMenuOpen((open) => !open)}
                >
                  <Tag size={16} aria-hidden="true" />
                  <span>{labelFilter === 'all' ? 'Label' : labelFilter}</span>
                  <CaretDown size={11} aria-hidden="true" />
                </button>
                {labelMenuOpen && (
                  <PickerMenu
                    label="label"
                    searchPlaceholder="Filter labels..."
                    items={labelPickerItems}
                    selectedId={labelFilter}
                    opener={labelBtnRef.current}
                    onChoose={(id) => {
                      setLabelFilter(id)
                      setLabelMenuOpen(false)
                    }}
                    onClose={() => setLabelMenuOpen(false)}
                  />
                )}
              </div>
            )}
          </div>
        )}

        {!project && answered && !notice ? (
          <section className="op-empty-box">
            <p>Add a project folder to see its issues and pull requests.{awayNote ? ` ${awayNote}` : ''}</p>
            {onAddProject && (
              <button type="button" className="op-btn op-btn--sm" onClick={onAddProject}>Add project</button>
            )}
          </section>
        ) : notice ? (
          <section className="op-empty-box op-reason" role="status" aria-labelledby={noticeId}>
            <div>
              <h2 id={noticeId} className="pv">{notice.title}</h2>
              <p className="pv">{notice.text}</p>
              {notice.command && <code>{notice.command}</code>}
            </div>
            <div className="op-btn-row">
              {notice.link && (
                <a className="op-btn op-btn--sm" href={notice.link.url} target={webLinkTarget} rel="noreferrer">
                  {notice.link.label} <ArrowSquareOut size={14} aria-hidden="true" />
                </a>
              )}
              {notice.steps.map((step) => STEPS[step]())}
            </div>
          </section>
        ) : !project || list.status === 'loading' ? (
          <PanelSkeleton label={project ? `Loading ${noun} for ${project.name}` : 'Loading projects'} />
        ) : visible.length === 0 ? (
          <section className="op-empty-box">
            <p>
              {activeItems.length === 0
                ? <><span className="pv">{project.name}</span> has no {stateFilter === 'all' ? '' : `${stateFilter} `}{noun}.</>
                : `No ${noun} match.`}
            </p>
            {activeItems.length > 0 && hasFilters && (
              <button
                type="button"
                className="op-btn op-btn--sm"
                onClick={() => {
                  setQuery('')
                  setLabelFilter('all')
                  setSourceFilter('all')
                }}
              >
                Clear filters
              </button>
            )}
          </section>
        ) : tab === 'issues' ? (
          <ul className="op-list" aria-label="Issues">
            {visible.map((issue) => {
              const issueHref = safeExternalUrl(issue.url)
              return (
                <li key={issue.id} className="op-list-item">
                  <div className="op-row-main">
                    <span
                      className={`op-state-dot${issue.state === 'open' ? ' is-open' : ' is-closed'}`}
                      aria-hidden="true"
                    />
                    <div className="op-row-copy">
                      <span className="op-row-title pv">{issue.title}</span>
                      <div className="op-meta-row">
                        <span className="op-mono">{issue.key}</span>
                        {issue.source === 'linear' && (
                          <span className="op-tone-accent">Linear</span>
                        )}
                        {issue.labels.slice(0, 3).map((lbl) => (
                          <span key={lbl} className="op-chip pv">
                            {lbl}
                          </span>
                        ))}
                        {issue.author && <span className="pv">by {issue.author}</span>}
                      </div>
                    </div>

                    <div className="op-row-trailing">
                      {issueHref && (
                        <a
                          className="op-icon-btn"
                          href={issueHref}
                          target={webLinkTarget}
                          rel="noreferrer"
                          aria-label={`Open ${issue.key} in browser`}
                          title="Open in browser"
                        >
                          <ArrowSquareOut size={14} />
                        </a>
                      )}
                      <button
                        type="button"
                        className="op-btn op-btn--sm"
                        title="Start chat from issue"
                        aria-label={`Start chat from issue ${issue.key}`}
                        onClick={() => startChat(formatIssueChatPrompt(issue))}
                      >
                        <PaperPlaneTilt size={16} aria-hidden="true" />
                        <span className="op-btn-label">Start chat</span>
                      </button>
                    </div>
                  </div>
                </li>
              )
            })}
          </ul>
        ) : (
          <ul className="op-list" aria-label="Pull Requests">
            {visible.map((pr) => {
              const expanded = expandedPrId === pr.id
              const failingCount = pr.checksSummary.failing
              const passingCount = pr.checksSummary.passing
              return (
                <li key={pr.id} className="op-list-item">
                  <div className="op-row-main">
                    <button
                      type="button"
                      className="op-disclosure"
                      aria-expanded={expanded}
                      onClick={() => handleTogglePr(pr)}
                    >
                      {expanded ? (
                        <CaretDown size={12} weight="bold" aria-hidden="true" />
                      ) : (
                        <CaretRight size={12} weight="bold" aria-hidden="true" />
                      )}
                      <span
                        className={`op-state-dot${pr.state === 'open' ? ' is-open' : ' is-closed'}`}
                        aria-hidden="true"
                      />
                      <span className="op-row-copy">
                        <span className="op-row-title pv">{pr.title}</span>
                        <span className="op-meta-row">
                          <span className="op-mono">{pr.key}</span>
                          {pr.draft && <span>Draft</span>}
                          {pr.branch && (
                            <span className="op-mono pv">
                              {pr.branch}
                              {pr.baseBranch ? ` -> ${pr.baseBranch}` : ''}
                            </span>
                          )}
                          {failingCount > 0 && (
                            <span className="op-tone-danger">{failingCount} failing</span>
                          )}
                          {rowNote?.id === pr.id && rowNote.text && (
                            <span role="status">{rowNote.text}</span>
                          )}
                          {failingCount === 0 && passingCount > 0 && (
                            <span className="op-tone-ok">{passingCount} passing</span>
                          )}
                        </span>
                      </span>
                    </button>

                    {pr.state === 'open' && <div className="op-row-trailing">
                      <button
                        type="button"
                        className={`op-btn op-btn--sm${failingCount > 0 ? ' op-btn--danger' : ''}`}
                        title="Start a chat to fix the failing checks"
                        aria-label={`Start a chat to fix the failing checks of ${pr.key}`}
                        disabled={rowNote?.busy}
                        onClick={() => startFromPr(pr, 'checks')}
                      >
                        <WarningCircle size={13} aria-hidden="true" />
                        Fix checks
                      </button>
                      <button
                        type="button"
                        className="op-btn op-btn--sm"
                        title="Start a chat to address the review comments"
                        aria-label={`Start a chat to address the review comments of ${pr.key}`}
                        disabled={rowNote?.busy}
                        onClick={() => startFromPr(pr, 'comments')}
                      >
                        <ChatCircleText size={13} aria-hidden="true" />
                        Address comments
                      </button>
                    </div>}
                  </div>

                  <MotionFold open={expanded}>{expanded && (
                    <div className="op-row-detail">
                      {prLoadingId === pr.id ? (
                        <p className="op-hint">Loading checks and review comments...</p>
                      ) : (
                        <div className="op-pr-grid">
                          <section className="op-subpanel">
                            <h3>CI Checks ({pr.checks.length})</h3>
                            {pr.checks.length === 0 ? (
                              <p className="op-hint">No CI checks reported.</p>
                            ) : (
                              <ul className="op-sublist">
                                {pr.checks.map((check) => (
                                  <li key={check.id} className="op-check-row">
                                    {check.status === 'passing' ? (
                                      <CheckCircle
                                        size={13}
                                        className="op-tone-ok"
                                        aria-hidden="true"
                                      />
                                    ) : check.status === 'failing' ? (
                                      <XCircle
                                        size={13}
                                        className="op-tone-danger"
                                        aria-hidden="true"
                                      />
                                    ) : (
                                      <Clock
                                        size={13}
                                        className="op-tone-muted"
                                        aria-hidden="true"
                                      />
                                    )}
                                    <span className="op-check-name pv">{check.name}</span>
                                    <span className="op-hint op-mono">{check.conclusion}</span>
                                  </li>
                                ))}
                              </ul>
                            )}
                          </section>

                          <section className="op-subpanel">
                            <h3>Review Comments ({pr.comments.length})</h3>
                            {pr.comments.length === 0 ? (
                              <p className="op-hint">No review comments.</p>
                            ) : (
                              <ul className="op-sublist">
                                {pr.comments.map((comment) => (
                                  <li key={comment.id} className="op-comment-row">
                                    <div className="op-meta-row">
                                      <span className="op-mono pv">
                                        {comment.path
                                          ? `${comment.path}${comment.line ? `:L${comment.line}` : ''}`
                                          : 'General'}
                                      </span>
                                      <span className="pv">@{comment.author}</span>
                                      {comment.resolved && <span>Resolved</span>}
                                      {comment.outdated && <span>Outdated</span>}
                                    </div>
                                    <p className="op-comment-body pv">{comment.body}</p>
                                  </li>
                                ))}
                              </ul>
                            )}
                          </section>
                        </div>
                      )}
                    </div>
                  )}</MotionFold>
                </li>
              )
            })}
          </ul>
        )}
        {project && !notice && activeItems.length >= ISSUE_LIMIT && (
          <p className="op-hint">Only the newest {ISSUE_LIMIT} {noun} are listed. Search on GitHub for older ones.</p>
        )}
      </div>
    </div>
  )
}
