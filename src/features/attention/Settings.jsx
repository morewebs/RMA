import { t } from '../../i18n/index.js'
import { SECRET_PATTERNS } from './secret.js'
import { rows } from './settings.js'

const [secretsRow] = rows

function AttentionSettings() {
  return (
    <div className="pn-list pn-list--tight">
      <div className="pn-row" data-stg="attention-secrets">
        <div>
          <div className="pn-name">{t(secretsRow.label)}</div>
          <div className="pn-detail">{t(secretsRow.detail)}</div>
          <div className="pn-detail"><code>{SECRET_PATTERNS.join('  ')}</code></div>
        </div>
      </div>
    </div>
  )
}

export default { attention: AttentionSettings }
