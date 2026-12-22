// The sample chats, in a window of their own over the console. The real chats
// underneath are not touched; a real request shows as a line here.

import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { X } from '@phosphor-icons/react'
import { DecisionCard } from '../ChatView.jsx'
import { useDialog } from '../dialog-focus.js'
import { signalRows } from '../features/notify/signals.js'
import { harnessName } from '../harness-names.js'
import { formatNumber, t } from '../i18n/index.js'
import { formatDuration } from '../recap-summary.js'
import { useConsole } from '../state/console.jsx'
import { APPROVAL, PLAN_USED, RECAP, REPORTERS, playSample } from './script.js'
import { sampleChats } from './store.js'
import '../devices.css'
import './demo.css'

export default function SampleChats() {
  const open = useSyncExternalStore(sampleChats.subscribe, sampleChats.read)
  return open ? <Window /> : null
}

function Window() {
  const { sessions, chats, archived, devices, thisDevice } = useConsole()
  const waiting = signalRows({ sessions, chats, archived, devices, thisDevice }).some((row) => row.attention)
  const live = useRef(waiting)
  live.current = waiting
  const panelRef = useRef(null)
  useDialog(panelRef, sampleChats.stop)
  const [state, setState] = useState(null)
  const player = useRef(null)
  // The story box has one height, so it follows its own newest line.
  const story = useRef(null)
  useEffect(() => {
    if (story.current) story.current.scrollTop = story.current.scrollHeight
  }, [state])

  useEffect(() => {
    player.current = playSample({ onState: setState, waiting: () => live.current })
    return () => player.current.stop()
  }, [])

  return (
    <div className="dv-modal-backdrop">
      <div className="dv-modal dm-modal" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label={t('Sample chats')}>
        <div className="dv-modal-head">
          <h2 className="dv-modal-title">{t('Sample chats')}</h2>
          <button type="button" className="dv-modal-close" onClick={sampleChats.stop} aria-label={t('Stop sample chats')}>
            <X size={14} weight="bold" />
          </button>
        </div>
        <p className="pn-detail dm-banner" role="status">
          {waiting ? t('A real chat needs you. Stop the sample chats to answer it.') : t('Made up data. Nothing is sent or saved, and your real chats are safe.')}
        </p>
        <div className="dm-body" ref={story}>
          <ul className="dm-list dm-chats">
            {state?.sessions.map((chat) => (
              <li key={chat.id} className="dm-row"><span className="pn-name">{chat.title}</span><span className="pn-detail">{harnessName(chat.app)}</span></li>
            ))}
          </ul>
          <ul className="dm-list">
            {state?.steps.map((line) => <li key={line} className="pn-detail dm-row">{line}</li>)}
          </ul>
          {state?.chat && (
            <div className="dm-chat">
              <div className="pn-name">{state.chat.question}</div>
              <div className="pn-detail">{state.chat.answer}</div>
            </div>
          )}
          {state?.recap && (
            <div className="dm-chat">
              <div className="pn-name">{t('Weekly recap')}</div>
              <div className="pn-detail">
                {t('{turns} turns, {time} with Apps, {lines} lines added', { turns: formatNumber(RECAP.turns), time: formatDuration(RECAP.minutes), lines: formatNumber(RECAP.lines) })}
              </div>
            </div>
          )}
        </div>
        {/* The request has its own reserved room, so the story above never jumps. */}
        <div className="dm-ask">
          {state?.ask === 'approval' && (
            <DecisionCard item={APPROVAL} onAnswer={(_, option) => player.current.answer(option)} chatId={null} busy={false} reachable />
          )}
          {state?.ask === 'question' && (
            <div role="group" aria-label={t('Which test reporter format?')}>
              <div className="pn-name">{t('Which test reporter format?')}</div>
              <div className="dm-options">
                {REPORTERS.map((name) => <button key={name} type="button" className="pn-btn" onClick={() => player.current.answer(name)}>{name}</button>)}
              </div>
            </div>
          )}
        </div>
        <div className="dm-foot">
          <span className="pn-detail">{t('Sample plan usage: {first}% and {second}%', { first: PLAN_USED[0], second: PLAN_USED[1] })}</span>
          <button type="button" className="pn-btn" onClick={sampleChats.stop}>{t('Stop sample chats')}</button>
        </div>
      </div>
    </div>
  )
}
