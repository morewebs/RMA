// The strip above the message box while a chat's App has tasks running, and
// the list it opens upward. The strip takes its room from the messages above
// it, so the message box never moves.

import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from 'react'
import { CaretRight, CaretUp, TerminalWindow, WarningCircle } from '@phosphor-icons/react'
import MotionFold from './MotionFold.jsx'
import { errorCopy } from './error-copy.js'
import { useEscLayer } from './esc-layer.js'
import { usePrivacyMode } from './privacy.js'
import { ranFor, stripWords, taskCommandLabel } from './running-tasks.js'
import { roomAbove } from './room-above.js'
import { elapsedLabel } from './step-words.js'
import { useBack } from './use-back.js'
import { useRunningTasks } from './use-running-tasks.js'
import { animateMotion, motionAllowed } from './workspace-motion.js'
import './task-strip.css'

function TaskOutput({ output }) {
  const ref = useRef(null)
  useLayoutEffect(() => {
    const box = ref.current
    const line = box.firstElementChild
    let height = line.offsetHeight
    let movement
    const watch = new ResizeObserver(() => {
      const next = line.offsetHeight
      if (next === height) return
      const from = movement?.playState === 'running' ? box.getBoundingClientRect().height : height
      height = next
      movement?.cancel()
      if (motionAllowed()) movement = animateMotion(box, [{ height: `${from}px` }, { height: `${next}px` }], {
        duration: 160, easing: 'ease-out',
      })
    })
    watch.observe(line)
    return () => { watch.disconnect(); movement?.cancel() }
  }, [])
  return <dd className="ts-detail-output" ref={ref}><span>{output ? <code className="pv">{output}</code> : 'No output yet'}</span></dd>
}

function TaskRow({ task, expanded, onInspect, readAt, now, canAct, onStop }) {
  const [stopping, setStopping] = useState(false)
  const [problem, setProblem] = useState(null)
  const id = useId()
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
  const name = task.titleIsCommand ? taskCommandLabel(task.title) : task.title
  const preview = task.output || (!task.titleIsCommand && task.command !== name ? task.command : '')
  return (
    <li className="ts-row" data-failed={task.failed || undefined}>
      <div className="ts-row-bar">
        <button type="button" className="ts-inspect" aria-expanded={expanded} aria-controls={`${id}-details`}
          aria-labelledby={`${id}-name`} aria-describedby={`${id}-state`} onClick={onInspect}>
          <CaretRight className="ts-disclosure" size={12} aria-hidden="true" />
          <span className="ts-name pv" title={privacy ? undefined : task.title} id={`${id}-name`} data-command={task.titleIsCommand || undefined}>{name}</span>
          <span className="ts-time" id={`${id}-state`}>
            {task.failed && <WarningCircle size={13} aria-hidden="true" />}
            {task.failed ? `Failed · ${time}` : time}
          </span>
          <code className="ts-preview pv" title={privacy ? undefined : preview}>{preview}</code>
        </button>
        {task.canStop && (
          <button type="button" className="ts-stop" disabled={stopping || !canAct} onClick={stop} aria-label="Stop this task">
            {stopping ? 'Stopping' : 'Stop'}
          </button>
        )}
      </div>
      <MotionFold open={expanded} id={`${id}-details`}>
        <dl className="ts-details">
          {task.command && <div><dt>Command</dt><dd><code className="pv">{task.command}</code></dd></div>}
          <div>
            <dt>Latest output</dt>
            <TaskOutput output={task.output} />
          </div>
        </dl>
      </MotionFold>
      {problem && <p className="ts-problem" role="alert">{problem}</p>}
    </li>
  )
}

function TaskList({ id, tasks, readAt, canAct, onStop, onClose, stripRef }) {
  const ref = useRef(null)
  const [inspected, setInspected] = useState(null)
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
    <div className="ts-list" id={id} ref={ref} role="group" aria-label="Background tasks">
      <ul>
        {tasks.map((task) => <TaskRow key={task.id} task={task} readAt={readAt} now={Math.max(now, readAt)}
          expanded={inspected === task.id} onInspect={() => setInspected((current) => current === task.id ? null : task.id)}
          canAct={canAct} onStop={onStop} />)}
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
