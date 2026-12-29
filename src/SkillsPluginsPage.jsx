import { BookOpen, PuzzlePiece } from '@phosphor-icons/react'
import './skills-plugins.css'
import { UpdateBadge } from './PluginUpdates.jsx'
import { PageMachinePicker } from './PageMachine.jsx'

export default function SkillsPluginsPage({ view, onSelect, children }) {
  return (
    <section className="skills-plugins" aria-label="Skills & Plugins">
      <header className="skills-plugins-head">
        <div className="skills-plugins-title" data-page-head="">
          <h1 data-page-head="">Skills &amp; Plugins</h1>
          <PageMachinePicker />
        </div>
        <nav aria-label="Skills & Plugins">
          {['skills', 'plugins'].map(id => (
            <button type="button" key={id} aria-current={view === id ? 'page' : undefined}
              onClick={() => { if (view !== id) onSelect(id) }}>
              {id === 'skills' ? <BookOpen size={17} aria-hidden="true" /> : <PuzzlePiece size={17} aria-hidden="true" />}
              {id === 'skills' ? 'Skills' : 'Plugins'}
              {id === 'plugins' && <UpdateBadge />}
            </button>
          ))}
        </nav>
      </header>
      {children}
    </section>
  )
}
