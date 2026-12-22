// The first run's rehearsal of a request: the real card, an answer that goes
// nowhere. It is told through the notification path, marked as practice, so it
// is never pushed to a phone.

import { useEffect, useState } from 'react'
import { DecisionCard } from './ChatView.jsx'
import { notify, settle } from './features/notify/notify.js'
import { signalRows } from './features/notify/signals.js'
import { t } from './i18n/index.js'
import { PRACTICE_ITEM, canShowPractice, practiceReply } from './onboarding-story.js'
import { useConsole } from './state/console.jsx'

export default function PracticeStep({ onContinue }) {
  const { sessions, chats, archived, devices, thisDevice } = useConsole()
  const [choice, setChoice] = useState(null)
  const waiting = signalRows({ sessions, chats, archived, devices, thisDevice }).some((row) => row.attention)
  const show = canShowPractice({ waiting }) && !choice

  useEffect(() => {
    if (!show) return
    const key = `practice:${Date.now()}`
    notify('approval', { key, practice: true, toast: false, quiet: ['os'], title: t('Practice') })
    return () => settle(key)
  }, [show])

  return (
    <>
      <h1 className="ob-title">{t('Try an approval')}</h1>
      <p className="ob-sub">{t('An App asks like this before it runs something. This one is practice.')}</p>
      {/* One height for the card and for what follows it, so the buttons stay put. */}
      <div className="ob-practice">
        {choice ? (
          <p className="ob-sub" role="status">{t(practiceReply(choice))}</p>
        ) : waiting ? (
          <p className="ob-sub" role="status">{t('A real request is waiting, so there is no practice now.')}</p>
        ) : (
          <div role="group" aria-label={t('Practice')}>
            <div className="pn-detail">{t('Practice')} · Bash</div>
            <DecisionCard item={PRACTICE_ITEM} onAnswer={(_, option) => setChoice(option)} chatId={null} busy={false} reachable />
          </div>
        )}
      </div>
      <button type="button" className={choice ? 'ob-cta ob-cta--primary' : 'ob-cta'} onClick={onContinue}>
        {choice ? t('Continue') : t('Skip')}
      </button>
    </>
  )
}
