// A dropped file as a message. It opens in the mail app; sending is done there.

import { Check } from '@phosphor-icons/react'
import { t } from '../../../i18n/index.js'

export default function Email({ mail, onMail, onSend, onCancel, onKeyboard, onTyping }) {
  if (mail.done) {
    return <div className="isl-empty" role="status"><span><Check aria-hidden="true" /> {t('Handed to your mail app.')}</span></div>
  }
  const field = (name) => ({
    value: mail[name],
    'aria-label': { to: t('To'), subject: t('Subject'), body: t('Message') }[name],
    onPointerDown: (event) => onKeyboard(event.currentTarget),
    onChange: (event) => {
      onMail({ [name]: event.target.value })
      onTyping()
    },
  })
  return (
    <form className="isl-mail" onSubmit={(event) => {
      event.preventDefault()
      onSend()
    }} onKeyDown={(event) => {
      // In the message, Enter is a new line.
      if (event.key !== 'Enter' || !(event.ctrlKey || event.metaKey)) return
      event.preventDefault()
      onSend()
    }}>
      <div className="isl-name pv">{t('Email {name}', { name: mail.file.name })}</div>
      <input className="isl-field isl-autofocus pv" type="text" inputMode="email" placeholder="address@example.com" {...field('to')} />
      <input className="isl-field pv" type="text" placeholder={t('Subject')} {...field('subject')} />
      <textarea className="isl-field pv" rows={2} placeholder={t('Message')} {...field('body')} />
      <div className="isl-new-row">
        <button type="submit" className="isl-text-button isl-primary" disabled={mail.busy}>
          {mail.busy ? t('Waiting for your mail app') : t('Open in mail app')}
        </button>
        <button type="button" className="isl-text-button" onClick={onCancel}>{t('Cancel')}</button>
        <span className="isl-hint is-error" role="alert">{mail.error}</span>
      </div>
    </form>
  )
}
