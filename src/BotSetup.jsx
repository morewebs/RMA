import { useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import {
  ArrowUp, CaretLeft, CaretRight, CaretDoubleRight, MagnifyingGlass, Plus,
  SlidersHorizontal, SquaresFour, UploadSimple, Users, X,
} from '@phosphor-icons/react'
import { createBotFromTemplate, uniqueBotId } from './bots.js'
import { errorCopy } from './error-copy.js'
import { BOT_FACES, botFace, faceAvatar } from './bot-faces.js'
import BotFace from './BotFace.jsx'
import './bot-setup.css'

const roles = [
  {
    title: 'Day-to-day tasks', hint: 'Plan my day, organize notes, keep track of loose ends',
    name: 'Executive Assistant', description: 'Help me organize my day and keep track of tasks.',
    question: 'Where should I start?', choices: ['Plan my day', 'Turn notes into action items', 'Prioritize my to-do list'],
  },
  {
    title: 'A specific business', hint: 'Projects, customers, team updates',
    name: 'Business Assistant', description: 'Help me keep my business organized.',
    question: 'Which part of the business should I focus on?', choices: ['Project updates', 'Customer replies', 'Meeting notes'],
  },
  {
    title: 'Content and writing', hint: 'Scripts, posts and newsletters in my voice',
    name: 'Writing Assistant', description: 'Help me write and edit in my own voice.',
    question: 'What do you usually write?', choices: ['Emails and replies', 'Social posts', 'Articles and newsletters'],
  },
  {
    title: 'Research and monitoring', hint: 'Compare options, explore topics, summarize findings',
    name: 'Researcher', description: 'Research topics, compare options and turn findings into clear briefs.',
    question: 'What kind of research first?', choices: ['Markets and competitors', 'A person or company', 'A decision I’m weighing'],
  },
]

function Question({ title, choices, onAnswer, onDismiss, onCustom }) {
  const [custom, setCustom] = useState('')
  const field = useRef(null)
  return (
    <section className="bs-question" aria-label={title}>
      <button className="bs-close" type="button" aria-label="Dismiss choices" onClick={onDismiss}><X /></button>
      <strong>{title}</strong>
      <p>Pick one or type your own answer.</p>
      <div className="bs-choices">
        {choices.map(({ title, hint }, index) => (
          <button type="button" key={title} onClick={() => title === 'Something else' ? field.current.focus() : onAnswer(index)}>
            <kbd aria-hidden="true">{String.fromCharCode(65 + index)}</kbd>
            <span>{title}{hint && <small>{hint}</small>}</span>
          </button>
        ))}
      </div>
      <form className="bs-custom" onSubmit={event => {
        event.preventDefault()
        if (custom.trim()) onCustom(custom)
      }}>
        <input ref={field} aria-label="Type your own answer" placeholder="Type your own answer"
          value={custom} onChange={event => setCustom(event.target.value)} />
        {custom.trim() && <button type="submit" aria-label="Send custom answer"><ArrowUp /></button>}
      </form>
    </section>
  )
}

function filterBots(bots, query) {
  const term = query.trim().toLowerCase()
  return bots.filter(({ config, preferences }) => !preferences?.hidden &&
    `${config.name} ${config.title ?? ''} ${config.handle}`.toLowerCase().includes(term))
}

export function BotRoster({ target, bots, active, onNavigate, onSelect, onImport, onBack, closeDrawer, draft, onNew }) {
  const [query, setQuery] = useState('')
  if (!target) return null
  const matches = filterBots(bots, query)
  function go(action) {
    closeDrawer?.()
    action()
  }
  return createPortal(
    <div className="bot-setup bs-roster">
      <header>
        <button type="button" onClick={() => go(onBack)}><CaretLeft className="rtl-flip" />Back</button>
        <button type="button" aria-label="New bot" title="New bot"
          onClick={() => go(onNew ?? (() => onNavigate('new')))}><Plus /></button>
      </header>
      <label><MagnifyingGlass /><input type="search" placeholder="Search" aria-label="Search bots"
        value={query} onChange={e => setQuery(e.target.value)} /></label>
      <div className="bs-roster-list">
        {draft && !query && (
          <button type="button" aria-current="page" onClick={() => go(draft.resume)}>
            <BotFace avatar={draft.avatar} /><span>{draft.name}<small>{draft.label}</small></span>
          </button>
        )}
        {matches.map(({ config }) => (
          <button type="button" key={config.id} aria-current={config.id === active ? 'page' : undefined}
            onClick={() => go(() => onSelect(config.id))}>
            <BotFace botId={config.id} avatar={config.avatar} />
            <span>{config.name}<small>{config.title || `@${config.handle}`}</small></span>
          </button>
        ))}
        {query && !matches.length && <p>No matching bots</p>}
      </div>
      {bots.length > 0 && <button type="button" onClick={() => go(() => onNavigate('bots'))}><SquaresFour />All bots</button>}
      <button type="button" onClick={() => go(() => onNavigate('groups'))}><Users />Groups</button>
      <button type="button" onClick={() => go(onImport)}><UploadSimple />Import bot</button>
      <button type="button" onClick={() => go(() => onNavigate('templates'))}><SquaresFour />Templates</button>
    </div>,
    target,
  )
}

export default function BotSetup({ appId, appName, onAdvanced, onSave, ...roster }) {
  const { bots, onSelect, onNavigate } = roster
  const [time] = useState(() => new Date().toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' }))
  const [panel, setPanel] = useState(null)
  const [query, setQuery] = useState('')
  const [palette, setPalette] = useState(false)
  const [avatar, setAvatar] = useState(() => faceAvatar(BOT_FACES[(bots.length + 1) % BOT_FACES.length].id))
  const [name, setName] = useState('')
  const [label, setLabel] = useState('')
  const [description, setDescription] = useState('')
  const [notify, setNotify] = useState(true)
  const [input, setInput] = useState('')
  const [role, setRole] = useState(null)
  const [answers, setAnswers] = useState([])
  const [dismissed, setDismissed] = useState(false)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState('')
  const composer = useRef(null)
  const thread = useRef(null)
  const root = useRef(null)
  const displayName = name.trim() || 'New Bot'
  const ready = Boolean(description.trim())
  const matches = filterBots(bots, query)
  const showQuestion = !dismissed && (!answers.length || (role && answers.length === 1))
  useEffect(() => {
    const region = thread.current
    if (answers.length) region.scrollTop = region.scrollHeight
  }, [answers])

  function answer(text, choice) {
    const value = text.trim()
    if (!value || saving) return
    if (!answers.length) {
      setRole(choice)
      if (!name.trim()) setName(choice?.name ?? 'My Assistant')
      if (!label && choice) setLabel(choice.title)
    }
    const instruction = choice?.description ?? value
    setDescription(previous => [previous.trim(), instruction].filter(Boolean).join('\n'))
    setAnswers(previous => [...previous, value])
    setDismissed(false)
    setInput('')
    setError('')
    composer.current?.focus()
  }

  function draft() {
    const id = uniqueBotId(displayName, bots.map(bot => bot.config.id))
    const bot = createBotFromTemplate(null, { id, name: displayName, harnessId: appId })
    bot.config.avatar = avatar
    bot.config.title = label.trim() || null
    bot.soul_md = description.trim()
    bot.preferences.notify_level = notify ? 'all' : 'muted'
    return bot
  }

  async function create() {
    if (saving || !ready) return
    setSaving(true)
    try {
      await onSave(draft())
    } catch (err) {
      setError(errorCopy(err))
      setSaving(false)
    }
  }

  function toggleSettings() {
    const visible = panel ? panel === 'settings' : root.current.querySelector('.bs-settings').getClientRects().length > 0
    setPanel(visible ? 'closed' : 'settings')
  }

  return (
    <div className="bot-setup" data-panel={panel} ref={root}
      onKeyDown={e => {
        if (e.key !== 'Escape') return
        if (palette) setPalette(false)
        else setPanel('closed')
      }}>
      <BotRoster {...roster} onNew={() => { setPalette(true); setPanel('closed') }}
        draft={{ name: displayName, label, avatar, resume: () => { setPalette(false); setPanel(null) } }} />
      <main className="bs-chat">
        <header>
          <button type="button" className="bs-name" onClick={toggleSettings}><BotFace avatar={avatar} /><span>{displayName}</span></button>
          <button type="button" aria-label="Bot settings" onClick={toggleSettings}><SlidersHorizontal /></button>
        </header>
        {palette && (
          <section className="bs-palette" aria-label="Search or create bots">
            <label>To: <input autoFocus placeholder="Search or create bots" value={query} onChange={e => setQuery(e.target.value)} /></label>
            <button type="button" aria-label="Close search" className="bs-close" onClick={() => setPalette(false)}><X /></button>
            <div>
              <button type="button" onClick={() => {
                if (!name && query.trim()) setName(query.trim())
                setPalette(false)
                setQuery('')
                composer.current.focus()
              }}><Plus />{ready ? 'Continue bot setup' : 'Create new bot'}</button>
              <button type="button" onClick={() => onNavigate('groups')}><Users />Create group chat</button>
              {matches.map(({ config }) => <button type="button" key={config.id} onClick={() => onSelect(config.id)}>
                <BotFace avatar={config.avatar} botId={config.id} />{config.name}
              </button>)}
            </div>
          </section>
        )}
        <div className="bs-thread" ref={thread}>
          <time>Today {time}</time>
          <div className="bs-bubble">Hi! What’s the main thing you’d like me to help with?</div>
          {answers.map((text, index) => (
            <div key={index} className="bs-answer">{text}</div>
          ))}
          {showQuestion && (answers.length === 0 ? (
            <Question title="What should I focus on?" choices={[...roles, { title: 'Something else' }]}
              onAnswer={index => answer(roles[index].title, roles[index])}
              onDismiss={() => setDismissed(true)} onCustom={answer} />
          ) : (
            <Question key={role.question} title={role.question} choices={role.choices.map(title => ({ title }))}
              onAnswer={index => answer(role.choices[index])}
              onDismiss={() => setDismissed(true)} onCustom={answer} />
          ))}
          {dismissed && <button type="button" className="bs-bubble" onClick={() => setDismissed(false)}>Show choices</button>}
          {ready && !showQuestion && <div className="bs-bubble">You can add more instructions or create {displayName} now.</div>}
          {error && <p role="alert">{error}</p>}
        </div>
        {ready && <div className="bs-confirm">
          <button type="button" onClick={() => setPanel('settings')}>{displayName}<CaretRight className="rtl-flip" /></button>
          <button type="button" className="bs-create" disabled={saving || !!input.trim()} onClick={create}>
            {saving ? 'Creating…' : 'Create bot'}
          </button>
        </div>}
        <form className="bs-composer" onSubmit={e => { e.preventDefault(); answer(input) }}>
          <button type="button" aria-label="Choose a template" onClick={() => onNavigate('templates')}><Plus /></button>
          <input aria-label="Message bot" ref={composer} value={input} onChange={e => setInput(e.target.value)}
            placeholder={ready ? 'Add more instructions' : `Message ${displayName}`} />
          <button type="submit" aria-label="Send answer" disabled={saving || !input.trim()}><ArrowUp weight="bold" /></button>
        </form>
      </main>
      <aside className="bs-settings" aria-label="Bot settings" inert={panel === 'closed'}>
        <header>
          <button type="button" aria-label="Back to setup" onClick={() => setPanel('closed')}><CaretLeft className="rtl-flip" /></button>
          Settings
          <button type="button" aria-label="Hide settings" onClick={() => setPanel('closed')}><CaretDoubleRight className="rtl-flip" /></button>
        </header>
        <button type="button" className="bs-face" title="Change bot face" aria-label="Change bot face"
          onClick={() => setAvatar(faceAvatar(BOT_FACES[(BOT_FACES.indexOf(botFace('', avatar)) + 1) % BOT_FACES.length].id))}>
          <BotFace avatar={avatar} />
        </button>
        <label>Name<input value={name} placeholder="New Bot" onChange={e => setName(e.target.value)} /></label>
        <label>Label (optional)<input placeholder="Research, marketing, admin" value={label} onChange={e => setLabel(e.target.value)} /></label>
        <label>Description<textarea rows={4} placeholder="What this bot is for" value={description}
          onChange={e => setDescription(e.target.value)} /></label>
        <button type="button" className="bs-notify" role="switch" aria-checked={notify} onClick={() => setNotify(!notify)}>
          <span>Notifications<small>Get notified when this bot finishes or needs input</small></span>
          <i aria-hidden="true" />
        </button>
        <button type="button" className="bs-advanced" onClick={() => onAdvanced(draft())}>
          <span>More options<small>{appName} · Ask for approval</small></span><CaretRight className="rtl-flip" />
        </button>
        <button type="button" className="bs-done" onClick={() => setPanel('closed')}>Done</button>
      </aside>
    </div>
  )
}
