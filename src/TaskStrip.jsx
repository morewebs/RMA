// The strip above the message box while a chat's App has tasks running, and
// the list it opens upward. The strip takes its room from the messages above
// it, so the message box never moves.

import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from 'react'
import { CaretUp, Circle, TerminalWindow, WarningCircle } from '@phosphor-icons/react'
import MotionFold from './MotionFold.jsx'
import { errorCopy } from './error-copy.js'
import { useEscLayer } from './esc-layer.js'
import { usePrivacyMode } from './privacy.js'
import { ranFor, stripWords, taskCommandLabel } from './running-tasks.js'
import { roomAbove } from './room-above.js'
import { elapsedLabel } from './step-words.js'
import { useBack } from './use-back.js'
import { useRunningTasks } from './use-running-tasks.js'
import './task-strip.css'

function TaskRow({ task, readAt, now, canAct, onStop }) {
  const [stopping, setStopping] = useState(false)
  const [problem, setProblem] = useState(null)
  // The blur does not reach a tooltip.
  const privacy = usePrivacyMode()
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
  const time = elapsedLabel(ranFor(task, readAt, now))
  return (
    <li className="ts-row" data-failed={task.failed || undefined}>
      <span className="ts-name pv" title={privacy ? undefined : task.title} data-command={task.titleIsCommand || undefined}>
        {task.titleIsCommand ? taskCommandLabel(task.title) : task.title}
      </span>
      {task.command && <code className="ts-command pv" title={privacy ? undefined : task.command}>{taskCommandLabel(task.command)}</code>}
      <code className="ts-output pv" title={privacy ? undefined : task.output}>{task.output}</code>
      <div className="ts-meta">
        <span className="ts-state">
          {task.failed ? <WarningCircle size={14} aria-hidden="true" /> : <Circle size={8} weight="fill" aria-hidden="true" />}
          {task.failed ? 'Failed' : 'Running'}
        </span>
        <span aria-hidden="true">·</span>
        <span className="ts-time">{time}</span>
        {task.canStop && (
          <button type="button" className="ts-stop" disabled={stopping || !canAct} onClick={stop} aria-label="Stop this task">
            {stopping ? 'Stopping' : 'Stop'}
          </button>
        )}
      </div>
      {problem && <p className="ts-problem" role="alert">{problem}</p>}
    </li>
  )
}

function TaskList({ id, tasks, readAt, canAct, onStop, onClose, stripRef }) {
  const ref = useRef(null)
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const tick = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(tick)
  }, [])
  useLayoutEffect(() => roomAbove(ref.current), [])
  useBack(true, onClose)
  useEscLayer(true, () => {
    onClose()
    stripRef.current?.focus({ preventScroll: true })
  })
  useEffect(() => {
    const outside = ({ target }) => {
      if (!ref.current?.contains(target) && !stripRef.current?.contains(target)) onClose()
    }
    window.addEventListener('pointerdown', outside)
    return () => window.removeEventListener('pointerdown', outside)
  }, [onClose, stripRef])
  return (
    <div className="ts-list" id={id} ref={ref} role="group" aria-labelledby={`${id}-title`}>
      <h2 className="ts-heading" id={`${id}-title`}>Background tasks</h2>
      <ul>
        {tasks.map((task) => <TaskRow key={task.id} task={task} readAt={readAt} now={Math.max(now, readAt)} canAct={canAct} onStop={onStop} />)}
      </ul>
    </div>
  )
}

export default function TaskStrip({ api, chatId, status, working, prompt, canAct = true }) {
  const { tasks, readAt, open, setOpen, stop } = useRunningTasks(api, chatId, { status, working, prompt })
  const stripRef = useRef(null)
  const listId = useId()
  const words = stripWords(tasks)
  const failed = tasks.some((task) => task.failed)
  const close = useCallback(() => setOpen(false), [setOpen])
  return (
    <div className="ts">
      <MotionFold key={chatId} open={Boolean(words)}>
        <div className="ts-pad">
          <button type="button" className="ts-strip" ref={stripRef} data-failed={failed || undefined}
            aria-expanded={open} aria-controls={open ? listId : undefined}
            onClick={() => setOpen(!open)}>
            {failed ? <WarningCircle size={14} aria-hidden="true" /> : <TerminalWindow size={14} aria-hidden="true" />}
            <span role="status">{words}</span>
            <CaretUp className="ts-caret" size={11} aria-hidden="true" />
          </button>
        </div>
      </MotionFold>
      {open && words && <TaskList id={listId} tasks={tasks} readAt={readAt} canAct={canAct} onStop={stop} onClose={close} stripRef={stripRef} />}
    </div>
  )
}
