// Settings for the web console. Signed-in Account sessions get the full
// desktop SettingsView against the selected machine; QR-paired guest sessions
// get the compact browser-only Appearance sheet.

import { useEffect, useRef, useState } from 'react'
import SettingsView from '../SettingsView.jsx'
import Toggle from '../Toggle.jsx'
import AppearanceSetting from '../AppearanceSetting.jsx'
import SidebarSearchSetting from '../SidebarSearchSetting.jsx'
import WebPushSection from './WebPushSection.jsx'
import WorkspaceSettings from './WorkspaceSettings.jsx'
import { useConsole } from '../state/console.jsx'
import { browserDeviceName } from './peer.js'
import {
  applyAppearance,
  applyDensity,
  applyPrivacyMode,
  applyReduceMotion,
  loadPrefs,
  savePrefs,
} from '../settings.js'
import '../devices.css'
import '../panels.css'

const VAPID_PUBLIC_KEY = (import.meta.env?.VITE_VAPID_PUBLIC_KEY ?? '').trim()

function ConnectedWebPushSection() {
  const { api, cloud } = useConsole()
  const subIdRef = useRef(null)
  const [initialEnabled, setInitialEnabled] = useState(false)

  useEffect(() => {
    if (!VAPID_PUBLIC_KEY || !api?.ready) return undefined
    let active = true
    api.call('GET', '/push/subscriptions')
      .then((res) => {
        if (!active) return
        const rows = Array.isArray(res?.subscriptions) ? res.subscriptions : []
        const mine = rows.find((item) => item?.platform === 'web_push')
        if (mine?.id) {
          subIdRef.current = mine.id
          setInitialEnabled(true)
        }
      })
      .catch(() => {})
    return () => { active = false }
  }, [api])

  if (!VAPID_PUBLIC_KEY || !api?.ready) return null

  return (
    <WebPushSection
      vapidPublicKey={VAPID_PUBLIC_KEY}
      deviceLabel={cloud?.device?.name || browserDeviceName()}
      initialEnabled={initialEnabled}
      onSubscribe={async (payload) => {
        const res = await api.call('POST', '/push/subscriptions', payload)
        if (res?.subscription?.id) subIdRef.current = res.subscription.id
      }}
      onUnsubscribe={async () => {
        if (subIdRef.current) {
          await api.call('DELETE', `/push/subscriptions/${encodeURIComponent(subIdRef.current)}`).catch(() => {})
          subIdRef.current = null
        }
      }}
      onSendTest={() => api.call('POST', '/push/test')}
    />
  )
}

export default function WebSettingsView({
  paired = false,
  onClose = null,
  onOpenChat = null,
  onAddProject = null,
  onBrowsePlugins = null,
  onOpenTeams = null,
  onSidebarSearchChange,
  onSidebarToolsChange = null,
  target = null,
  gateway = null,
  onPickMachine = null,
  activeMachineId = null,
  openDevice = null,
  onNewChat = null,
}) {
  if (!paired) {
    const preferences = (selection, onSelectEmbeddedSection) => (
      <SettingsView
        web
        onClose={onClose}
        onOpenChat={onOpenChat}
        onAddProject={onAddProject}
        onBrowsePlugins={onBrowsePlugins}
        onSidebarSearchChange={onSidebarSearchChange}
        onSidebarToolsChange={onSidebarToolsChange}
        target={selection ?? target}
        embeddedSection={selection?.section ?? null}
        onSelectEmbeddedSection={onSelectEmbeddedSection}
        extraAppearance={<ConnectedWebPushSection />}
      />
    )
    return gateway ? <WorkspaceSettings
      target={target} onClose={onClose} onOpenTeams={onOpenTeams}
      gateway={gateway} activeMachineId={activeMachineId} onPickMachine={onPickMachine} openDevice={openDevice}
      onOpenChat={onOpenChat} onNewChat={onNewChat}
      renderPreference={preferences}
    /> : preferences()
  }

  return (
    <PairedWebSettingsView
      onSidebarSearchChange={onSidebarSearchChange}
      target={target}
    />
  )
}

function PairedWebSettingsView({ onSidebarSearchChange, target }) {
  const [prefs, setPrefs] = useState(loadPrefs)
  const [saveError, setSaveError] = useState(false)
  const panelRef = useRef(null)
  useEffect(() => {
    if (!target?.key) return
    const row = panelRef.current?.querySelector(`[data-stg="${CSS.escape(target.key)}"]`)
    if (!row) return
    row.scrollIntoView({ block: 'nearest' })
    row.querySelector('button')?.focus({ preventScroll: true })
  }, [target])
  const set = (partial) => {
    if (!savePrefs(partial)) return false
    setPrefs((current) => ({ ...current, ...partial }))
    return true
  }
  return (
    <div className="panel" ref={panelRef}>
      <header className="dv-head">
        <div>
          <h1 className="dv-title">Settings</h1>
          <p className="dv-meta">The web console's own look, stored in this browser.</p>
        </div>
      </header>
      <h2 className="pn-section">Appearance</h2>
      <div className="pn-list pn-list--tight">
        <AppearanceSetting value={prefs.appearance} onChange={(appearance) => {
          const landed = set({ appearance })
          setSaveError(!landed)
          if (landed) applyAppearance(document, appearance)
        }} />
        <SidebarSearchSetting mode={prefs.sidebar_search} onChange={(mode) => {
          const landed = set({ sidebar_search: mode })
          setSaveError(!landed)
          if (landed) onSidebarSearchChange?.(mode)
        }} />
        <div className="pn-row" data-stg="appearance-density">
          <div>
            <div className="pn-name">Compact density</div>
            <div className="pn-detail">Pulls in the lists and sidebar rows.</div>
          </div>
          <Toggle
            checked={prefs.density === 'compact'}
            onChange={() => {
              const value = prefs.density === 'compact' ? 'comfortable' : 'compact'
              if (!set({ density: value })) return
              applyDensity(document, value)
            }}
            label="Compact density"
          />
        </div>
        <div className="pn-row" data-stg="appearance-motion">
          <div>
            <div className="pn-name">Reduce motion</div>
            <div className="pn-detail">Turns off animations.</div>
          </div>
          <Toggle
            checked={prefs.reduce_motion}
            onChange={() => {
              const value = !prefs.reduce_motion
              if (!set({ reduce_motion: value })) return
              applyReduceMotion(document, value)
            }}
            label="Reduce motion"
          />
        </div>
        <div className="pn-row" data-stg="appearance-privacy">
          <div>
            <div className="pn-name">Privacy mode</div>
            <div className="pn-detail">
              Blurs titles, projects, paths, device names, your email and the transcript.
            </div>
          </div>
          <Toggle
            checked={prefs.privacy_mode}
            onChange={() => {
              const value = !prefs.privacy_mode
              if (!set({ privacy_mode: value })) return
              applyPrivacyMode(document, value)
            }}
            label="Privacy mode"
          />
        </div>
      </div>
      {saveError && <p className="pn-error" role="status">The console could not save that setting, so it is unchanged.</p>}
    </div>
  )
}
