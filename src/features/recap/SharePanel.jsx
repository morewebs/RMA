import { useEffect, useRef, useState } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { X } from '@phosphor-icons/react'
import Toggle from '../../Toggle.jsx'
import { HarnessMark } from '../../brand-marks.jsx'
import { useDialog } from '../../dialog-focus.js'
import { useBack } from '../../use-back.js'
import { usePrivacyMode } from '../../privacy.js'
import { hasTauri } from '../../platform.js'
import { errorCopy } from '../../error-copy.js'
import { t } from '../../i18n/index.js'
import { useLanguage } from '../../i18n/react.jsx'
import { dayKey } from '../../recap-summary.js'
import { SHARE_H, SHARE_W, copyShareImage, drawShareImage, shareAssets, shareFileName, shareTokens } from './share.js'
import '../../devices.css'
import './recap.css'

// The desktop webview has no dependable download; saving there needs the shell.
const canDownload = () => !hasTauri && 'download' in HTMLAnchorElement.prototype

function loadImage(src) {
  return new Promise((resolve) => {
    const image = new Image()
    image.onload = () => resolve(image)
    image.onerror = () => resolve(null)
    image.src = src
  })
}

// An App's mark as a picture the canvas can draw, in the image's ink.
function appMarkSource(id, ink) {
  if (!id) return null
  // The mark sits in a sizing box; the canvas needs the drawing itself, with a
  // size of its own. A mark that is not a drawing leaves the words alone.
  let svg = renderToStaticMarkup(<HarnessMark harness={id} size={28} />).match(/<svg[\s\S]*<\/svg>/)?.[0]
  if (!svg) return null
  if (!svg.includes('xmlns=')) svg = svg.replace('<svg', '<svg xmlns="http://www.w3.org/2000/svg"')
  if (!/^<svg[^>]*\swidth=/.test(svg)) svg = svg.replace('<svg', '<svg width="56" height="56"')
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg.replaceAll('currentColor', ink))}`
}

/** The preview, its one choice and what can be done with the picture. */
export default function SharePanel({ summary, hideProjects, onHideProjects, onBack }) {
  const { lang } = useLanguage()
  const privacy = usePrivacyMode()
  const hidden = hideProjects || privacy
  const canvas = useRef(null)
  const [status, setStatus] = useState('')
  const [ready, setReady] = useState(false)

  useEffect(() => {
    let dropped = false
    setReady(false)
    const tokens = shareTokens()
    const mark = appMarkSource(summary.topAppId, tokens.ink)
    shareAssets(
      [loadImage(`${import.meta.env.BASE_URL}app-icon.svg`), mark ? loadImage(mark) : null],
      [
        ...['400', '500', '600'].map((weight) => document.fonts.load(`${weight} 40px Inter`)),
        document.fonts.load("400 40px 'Geist Mono'"),
      ],
    ).then(([appIcon, appMark]) => {
      const context = canvas.current?.getContext('2d')
      if (dropped || !context) return
      drawShareImage(context, summary, { tokens, hideProjects: hidden, mark: appIcon, appMark })
      setReady(true)
    })
    return () => { dropped = true }
  }, [summary, hidden, lang])

  async function changeHidden() {
    setStatus('')
    try {
      await onHideProjects(!hideProjects)
    } catch (error) {
      setStatus(errorCopy(error))
    }
  }

  async function copy() {
    if (await copyShareImage(canvas.current)) setStatus(t('Copied. Paste it anywhere.'))
    else setStatus(canDownload() ? t('Copying pictures isn’t available here. Use Save image.') : t('Copying pictures isn’t available here.'))
  }

  function save() {
    const link = document.createElement('a')
    link.download = shareFileName(dayKey(summary.weekStart))
    link.href = canvas.current.toDataURL('image/png')
    link.click()
    setStatus(t('Download started: {name}', { name: link.download }))
  }

  return (
    <div className="wr-share">
      <canvas ref={canvas} className="wr-share-canvas" width={SHARE_W} height={SHARE_H} role="img" aria-label={t('Picture of your week')} />
      <div className="wr-share-row">
        <span>{t('Hide project names')}</span>
        <Toggle label={t('Hide project names')} checked={hidden} onChange={changeHidden} disabled={privacy} />
      </div>
      {/* Always there, so the reason appearing moves nothing below it. */}
      <p className="wr-share-note">{privacy ? t('Privacy mode is on, so project names stay out of the image.') : ''}</p>
      <div className="wr-share-row">
        {canDownload() && <button type="button" className="pn-btn" onClick={save} disabled={!ready}>{t('Save image')}</button>}
        <button type="button" className="pn-btn" onClick={copy} disabled={!ready}>{t('Copy')}</button>
        {onBack && <button type="button" className="pn-btn" onClick={onBack}>{t('Back')}</button>}
      </div>
      <p className="wr-share-status" role="status">{status}</p>
    </div>
  )
}

export function ShareDialog({ onClose, ...panel }) {
  const panelRef = useRef(null)
  useBack(true, onClose)
  useDialog(panelRef, onClose)
  return (
    <div className="dv-modal-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose() }}>
      <div className="dv-modal wr-share-dialog" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label={t('Share your week')}>
        <div className="dv-modal-head">
          <h2 className="dv-modal-title">{t('Share your week')}</h2>
          <button type="button" className="dv-modal-close" onClick={onClose} aria-label={t('Close')}>
            <X size={14} weight="bold" />
          </button>
        </div>
        <SharePanel {...panel} />
      </div>
    </div>
  )
}
