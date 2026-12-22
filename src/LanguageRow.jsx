// Settings > Preferences > Appearance > Language. System, then each language
// that ships, in its own name. The choice applies at once and nothing is
// remounted, so the page stays where it was scrolled.

import { useEffect, useState } from 'react'
import { Translate } from '@phosphor-icons/react'
import PickerMenu from './PickerMenu.jsx'
import { isMobile } from './platform.js'
import { loadPrefs } from './settings.js'
import { useAnchoredPicker } from './use-anchored-picker.js'
import { chooseLanguage } from './i18n/boot.js'
import { LANGUAGES, languageError, t } from './i18n/index.js'
import { languageOptions } from './i18n/options.js'
import { useLanguage } from './i18n/react.jsx'

export default function LanguageRow() {
  const { lang } = useLanguage()
  const menus = useAnchoredPicker('language')
  const [picked, setPicked] = useState(() => loadPrefs().language)
  // null, or { saved: false }, or { saved: true, code } for a language that did
  // not load.
  const [problem, setProblem] = useState(null)
  // Another window may have changed the choice.
  useEffect(() => setPicked(loadPrefs().language), [lang])

  const { items, selectedId } = languageOptions(picked)
  const nameOf = (code) => LANGUAGES.find((entry) => entry.code === code)?.name ?? code

  const choose = async (code) => {
    menus.close()
    const { saved } = await chooseLanguage(code)
    setPicked(loadPrefs().language)
    const failed = languageError()
    setProblem(!saved ? { saved } : failed ? { saved, code: failed.code } : null)
  }

  const detail = () => {
    if (problem && !problem.saved) return t('The console could not save that setting, so it is unchanged.')
    if (problem) return t('{name} could not be loaded, so the language is unchanged.', { name: nameOf(problem.code) })
    return isMobile
      ? t("The language RMA shows. System follows this phone's languages when RMA has one of them, else English.")
      : t("The language RMA shows. System follows this computer's languages when RMA has one of them, else English.")
  }

  return (
    <div className="pn-row" data-stg="appearance-language">
      <div>
        {/* The mark finds the row for someone who cannot read its name. */}
        <div className="pn-name">
          <Translate size={14} aria-hidden="true" /> {t('Language')}
        </div>
        <div className="pn-detail" role={problem ? 'status' : undefined}>{detail()}</div>
      </div>
      <button type="button" className="pn-btn" {...menus.trigger('language')}>
        {selectedId ? nameOf(selectedId) : t('System')}
      </button>
      {menus.isOpen('language') && (
        <PickerMenu
          label={t('Language')}
          searchPlaceholder={t('Search')}
          items={items}
          selectedId={selectedId}
          onChoose={choose}
          {...menus.menu}
        />
      )}
    </div>
  )
}
