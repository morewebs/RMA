// Running commands live with the composer. Looking at one doesn't cover
// messages or dismiss the output when the user starts typing.
import { useEffect, useId, useLayoutEffect, useRef, useState } from 'react'
import { CaretDown, CaretLeft, CaretRight, CaretUp, Check, Copy, Stop, Terminal, WarningCircle } from '@phosphor-icons/react'
import MotionFold from './MotionFold.jsx'
import { errorCopy } from './error-copy.js'
import { useEscLayer } from './esc-layer.js'
import { usePrivacyMode } from './privacy.js'
import { ranFor, stripWords, taskLabel } from './running-tasks.js'
import { roomAbove } from './room-above.js'
import { elapsedLabel } from './step-words.js'
import { useBack } from './use-back.js'
import { useRunningTasks } from './use-running-tasks.js'
import { animateMotion, motionAllowed } from './workspace-motion.js'
import './task-strip.css'

// The bottom of the strip stays put. Ease changes in the space taken from
// the transcript, including when output arrives after the command.
function useStripHeight(ref) {
  const measure = useRef(null)
  useLayoutEffect(() => {
    const box = ref.current
    const content = box.firstElementChild
    const release = roomAbove(box)
    let height = content.offsetHeight
    let movement
    measure.current = () => {
      const next = content.offsetHeight
      if (next === height) return
      const from = movement?.playState === 'running' ? box.getBoundingClientRect().height : height
      height = next
      movement?.cancel()
      if (motionAllowed()) movement = animateMotion(box, [{ height: `${from}px` }, { height: `${next}px` }], {
        duration: 180, easing: 'cubic-bezier(.22, .72, .18, 1)',
      })
    }
    const watch = new ResizeObserver(measure.current)
    watch.observe(content)
    return () => { measure.current = null; release(); watch.disconnect(); movement?.cancel() }
  }, [ref])
  // Catch content updates before the browser lays out the next frame.
  useLayoutEffect(() => { measure.current?.() })
}

function TaskText({ label, text }) {
  const [result, setResult] = useState(null)
  useEffect(() => {
    if (!result) return
    const timer = setTimeout(() => setResult(null), 2000)
    return () => clearTimeout(timer)
  }, [result])
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text)
      setResult('Copied')
    } catch {
      setResult('Copy failed')
    }
  }
  return (
    <div className="ts-text">
      <div>
        <span className="ts-label">{label} <span role="status">{result}</span></span>
        {text ? <code className="pv">{text}</code> : <span className="ts-empty">No output yet</span>}
      </div>
      {text && <button type="button" className="ts-copy" aria-label={`Copy ${label.toLowerCase()}`}
        title={`Copy ${label.toLowerCase()}`} onClick={copy}>
        {result === 'Copied' ? <Check size={16} aria-hidden="true" /> : <Copy size={16} aria-hidden="true" />}
      </button>}
    </div>
  )
}

function TaskMark({ failed }) {
  return failed ? <WarningCircle className="ts-warning" size={16} aria-hidden="true" />
    : <Terminal className="ts-running" size={16} weight="bold" aria-hidden="true" />
}

function TaskRow({ task, active, select, readAt, now, canAct, onStop, privacy }) {
  const [stopping, setStopping] = useState(false)
  const [problem, setProblem] = useState(null)
  const detail = useRef(null)
  const id = useId()
  const expanded = task === active
  const { name, port } = taskLabel(task)
  const time = elapsedLabel(ranFor(task, readAt, now))
  const preview = problem || task.output || (!task.titleIsCommand && task.command !== name ? task.command : '')
  const state = task.failed ? 'Failed' : stopping ? 'Stopping' : 'Running'
  useLayoutEffect(() => {
    if (problem && detail.current) detail.current.scrollTop = 0
  }, [problem])
  const stop = async () => {
    setStopping(true)
    setProblem(null)
    try {
      await onStop(task.id)
    } catch (err) {
      setProblem(errorCopy(err))
      setStopping(false)
    }
  }
  return (
    <div hidden={active && !expanded} data-failed={task.failed || undefined}>
      <div className="ts-line">
        <button type="button" className="ts-inspect" aria-expanded={expanded} aria-controls={expanded ? id : undefined}
          aria-label={`${expanded ? 'Back to tasks' : 'Inspect task'}: ${name}${port ? ' on port ' + port : ''}, ${state}`}
          onClick={() => select(expanded ? null : task.id)}>
          {expanded ? <CaretLeft size={16} aria-hidden="true" /> : <TaskMark failed={task.failed} />}
          <span className="ts-name pv" title={privacy ? undefined : task.title}>{name}</span>
          {port && <span className="ts-port pv">:{port}</span>}
          {!expanded && <span className="ts-preview pv" title={privacy ? undefined : preview}>{preview}</span>}
          <span className="ts-time">{task.failed ? `Failed · ${time}` : stopping ? 'Stopping' : time}</span>
          {!expanded && <CaretRight size={13} aria-hidden="true" />}
        </button>
        {expanded && task.canStop && <button type="button" className="ts-stop"
          disabled={stopping || !canAct} onClick={stop} aria-label="Stop this task">
          <Stop size={13} weight="fill" aria-hidden="true" />Stop
        </button>}
      </div>
      {expanded && <div className="ts-detail" id={id} ref={detail}>
        {problem && <p className="ts-problem pv" role="alert">{problem}</p>}
        <TaskText label="Latest output" text={task.output} />
        {task.command && <TaskText label="Command" text={task.command} />}
      </div>}
    </div>
  )
}

function TaskShelf({ tasks, active, select, readAt, canAct, stop }) {
  const ref = useRef(null)
  const listId = useId()
  const [all, setAll] = useState(false)
  const [now, setNow] = useState(Date.now)
  const privacy = usePrivacyMode()
  const many = tasks.length > 3
  const collapsed = many && !all && !active
  const inspecting = Boolean(active || (many && all))
  const ticking = active ? !active.failed : !collapsed && tasks.some((task) => !task.failed)
  const close = () => {
    const shelf = ref.current
    if (shelf?.contains(document.activeElement)) {
      shelf.querySelector('.ts-inspect[aria-expanded="true"]')?.focus({ preventScroll: true })
    }
    if (active) select(null)
    else setAll(false)
  }
  useStripHeight(ref)
  useBack(inspecting, close)
  useEscLayer(inspecting, close)
  useEffect(() => {
    if (!ticking) return
    const tick = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(tick)
  }, [ticking])
  return (
    <div className="ts" ref={ref} role="group" aria-label="Background tasks">
      <div className="ts-body">
        {many && !active && <button type="button" className="ts-inspect" aria-expanded={all} aria-controls={listId}
          onClick={() => setAll(!all)}>
          <TaskMark failed={tasks.some((task) => task.failed)} />
          <span className="ts-name">{stripWords(tasks)}</span>
          {!all && <span className="ts-preview pv">{tasks.map((task) => taskLabel(task).name).join(', ')}</span>}
          {all ? <CaretDown size={13} aria-hidden="true" /> : <CaretUp size={13} aria-hidden="true" />}
        </button>}
        <div id={listId} className={active ? 'ts-focus' : 'ts-list'} hidden={collapsed}>
          {tasks.map((task) => <TaskRow key={task.id} task={task} active={active} select={select}
            readAt={readAt} now={Math.max(now, readAt)} privacy={privacy} canAct={canAct} onStop={stop} />)}
        </div>
      </div>
    </div>
  )
}

export default function TaskStrip({ api, chatId, status, working, prompt, canAct = true }) {
  const running = useRunningTasks(api, chatId, { status, working, prompt })
  return (
    <MotionFold key={chatId} open={running.tasks.length > 0}>
      <TaskShelf {...running} canAct={canAct} />
    </MotionFold>
  )
}
