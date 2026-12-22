import { useEffect, useState } from 'react'
import { useConsole } from '../../state/console.jsx'
import { errorCopy } from '../../error-copy.js'
import Toggle from '../../Toggle.jsx'
import { t } from '../../i18n/index.js'
import { createRecapClient } from './client.js'
import './recap.css'

function RecapSettings() {
  const { api } = useConsole()
  const [loaded, setLoaded] = useState(null)
  const [pending, setPending] = useState(false)
  const [notice, setNotice] = useState('')
  const [cleared, setCleared] = useState(false)
  const prefs = loaded?.api === api ? loaded.prefs : null
  const readError = loaded?.api === api ? loaded.error : null

  useEffect(() => {
    if (!api?.ready) return undefined
    const controller = new AbortController()
    // Use the same history route, without transferring past turns to Settings.
    createRecapClient(api).history(Math.ceil(Date.now() / 1000), controller.signal).then(
      ({ prefs: next }) => {
        if (!controller.signal.aborted) setLoaded({ api, prefs: next })
      },
      (error) => {
        if (!controller.signal.aborted) setLoaded({ api, error })
      },
    )
    return () => controller.abort()
  }, [api])

  useEffect(() => {
    if (!cleared) return undefined
    const timer = setTimeout(() => setCleared(false), 2400)
    return () => clearTimeout(timer)
  }, [cleared])

  async function changeEnabled() {
    if (!prefs || pending) return
    setPending(true)
    setNotice('')
    try {
      const next = await createRecapClient(api).setEnabled(!prefs.enabled)
      setLoaded({ api, prefs: next })
    } catch (error) {
      setNotice(errorCopy(error))
    } finally {
      setPending(false)
    }
  }

  async function clear() {
    if (!prefs || pending) return
    setPending(true)
    setNotice('')
    try {
      await createRecapClient(api).clear()
      setCleared(true)
    } catch (error) {
      setNotice(errorCopy(error))
    } finally {
      setPending(false)
    }
  }

  return (
    <div className="pn-list pn-list--tight">
      <div className="pn-row" data-stg="recap-history">
        <div>
          <div className="pn-name">{t('Keep a weekly history')}</div>
          <div className="pn-detail">{t('Counts and project folder names stay on this computer for 12 weeks. No prompts, commands or file contents.')}</div>
        </div>
        <Toggle label={t('Keep a weekly history')} checked={prefs?.enabled === true} onChange={changeEnabled} disabled={!prefs} pending={pending} />
      </div>
      <div className="pn-row" data-stg="recap-clear">
        <div>
          <div className="pn-name">{t('Clear history')}</div>
          <div className="pn-detail">{t('Remove the counts and project names already saved. Keep your preferences.')}</div>
        </div>
        <button type="button" className="pn-btn" onClick={clear} disabled={!prefs || pending || cleared}>
          {t('Clear history')}
        </button>
      </div>
      <div className="pn-detail wr-setting-status" role="status">
        {!api?.ready ? t('Connect to this computer to change weekly history settings.') : notice || (cleared ? t('History cleared.') : readError ? errorCopy(readError) : !prefs ? t('Loading weekly history settings') : '')}
      </div>
    </div>
  )
}

export default { recap: RecapSettings }
