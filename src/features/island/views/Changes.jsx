// What the turn in front has changed, file by file.

import { ArrowLeft } from '@phosphor-icons/react'
import { t, tn } from '../../../i18n/index.js'
import { MAX_LINES } from '../changes.js'

/** "+12 -3", in words for a screen reader. */
export function Counts({ added, removed }) {
  return (
    <span className="isl-counts">
      {added > 0 && <span className="is-add" aria-label={tn('{count} line added', '{count} lines added', added)}>+{added}</span>}
      {removed > 0 && <span className="is-del" aria-label={tn('{count} line removed', '{count} lines removed', removed)}>-{removed}</span>}
    </span>
  )
}

function File({ file }) {
  const lines = file.lines.slice(0, MAX_LINES)
  return (
    <section className="isl-change" aria-label={document.documentElement.hasAttribute('data-privacy') ? t('Changed file') : file.name}>
      <div className="isl-change-head">
        <span className="pv">{file.name}</span>
        <span className="isl-change-path pv">{file.path}</span>
        <Counts added={file.added} removed={file.removed} />
      </div>
      <pre className="isl-change-lines pv">
        {lines.map((line, i) => (
          <span key={i} className={`is-${line.kind}`}>
            <span aria-hidden="true">{line.kind === 'add' ? '+' : line.kind === 'del' ? '-' : ' '}</span>{line.text}
          </span>
        ))}
      </pre>
      {file.lines.length > lines.length && <p className="isl-hint">{t('Open the chat to see the rest.')}</p>}
    </section>
  )
}

export default function Changes({ changes, onBack }) {
  return (
    <div className="isl-changes">
      <div className="isl-changes-head">
        <button type="button" className="isl-button" aria-label={t('Back')} title={t('Back')} onClick={onBack}>
          <ArrowLeft aria-hidden="true" />
        </button>
        <span className="isl-name">{tn('{count} file changed', '{count} files changed', changes.files)}</span>
        <Counts added={changes.added} removed={changes.removed} />
      </div>
      <div className="isl-changes-list" tabIndex={0} role="region" aria-label={t('Changes')}>
        {changes.list.length ? changes.list.map((file, i) => <File key={`${file.key}:${i}`} file={file} />)
          : <p className="isl-hint">{t('No files changed in this turn.')}</p>}
      </div>
    </div>
  )
}
