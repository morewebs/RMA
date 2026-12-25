import SidebarSearchSetting from '../SidebarSearchSetting.jsx'
import SidebarShortcutsSetting from '../SidebarShortcutsSetting.jsx'
import Page, { PageNote } from './Page.jsx'
import { usePrefs, useShell } from './shell.js'

export default function Sidebar({ onSearchChange, onToolsChange }) {
  const { web } = useShell()
  const { prefs, setPref, note } = usePrefs()
  return (
    <Page id="sidebar" title="Sidebar" lead="What the sidebar shows and how its search works.">
      <div className="pn-list pn-list--tight">
        <SidebarSearchSetting mode={prefs.sidebar_search} onChange={(mode) => {
          if (setPref({ sidebar_search: mode })) onSearchChange?.(mode)
        }} />
      </div>
      <SidebarShortcutsSetting tools={prefs.sidebar_tools} web={web} onChange={tools => {
        if (!setPref({ sidebar_tools: tools })) return false
        onToolsChange?.(tools)
        return true
      }} />
      <PageNote>{note}</PageNote>
    </Page>
  )
}
