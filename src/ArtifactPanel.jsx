// Resizable versioned 6-kind Artifacts canvas (`document`, `slides`,
// `dashboard`, `sheet`, `diagram`, `page`) with accessible pointer + keyboard
// drag handle, version restore, anchored comments + Send to Bot, export menu,
// and strictly sandboxed `page` iframe with CSP `connect-src 'none'` and
// MessageChannel / MessagePort capability bridge with 1-time per-artifact consent.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import {
  Browser,
  CaretDown,
  CaretLeft,
  CaretRight,
  ChartBar,
  ChatText,
  Check,
  ClockCounterClockwise,
  Copy,
  DotsThree,
  DownloadSimple,
  FileText,
  FlowArrow,
  PaperPlaneTilt,
  Plus,
  PresentationChart,
  ShieldWarning,
  SidebarSimple,
  Table,
  X,
} from '@phosphor-icons/react'
import PickerMenu from './PickerMenu.jsx'
import { useDialog } from './dialog-focus.js'
import { errorCopy } from './error-copy.js'
import { renderMarkdown } from './markdown.js'
import { usePhoneLayout } from './phone-layout.js'
import { useConsole } from './state/console.jsx'
import { useBack } from './use-back.js'
import './BotSurfaces.css'

// ---- Pure helpers (tested directly in src/bot-surfaces.test.js) ----

export const DRAWER_WIDTH_STORAGE_KEY = 'openremote-drawer-width:artifact'
export const MIN_CHAT_WIDTH = 400
export const MIN_DRAWER_WIDTH = 320
export const DEFAULT_DRAWER_WIDTH = 480
export const KEYBOARD_RESIZE_STEP = 24

export const ARTIFACT_KINDS = [
  { id: 'document', label: 'Document', defaultExport: 'docx' },
  { id: 'slides', label: 'Slides', defaultExport: 'pptx' },
  { id: 'dashboard', label: 'Dashboard', defaultExport: 'html' },
  { id: 'sheet', label: 'Sheet', defaultExport: 'xlsx' },
  { id: 'diagram', label: 'Diagram', defaultExport: 'html' },
  { id: 'page', label: 'Page', defaultExport: 'html' },
]

export const EXPORT_FORMATS = [
  { id: 'xlsx', label: 'Excel (.xlsx)' },
  { id: 'docx', label: 'Word (.docx)' },
  { id: 'pptx', label: 'PowerPoint (.pptx)' },
  { id: 'md', label: 'Markdown (.md)' },
  { id: 'html', label: 'HTML (.html)' },
]

export const PAGE_SANDBOX_ATTR = 'allow-scripts'
export const PAGE_STRICT_CSP =
  "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; connect-src 'none'; form-action 'none'; base-uri 'none';"

/**
 * Clamps the artifact drawer width while honoring both the 320px drawer floor
 * and the 400px chat transcript floor.
 */
export function clampDrawerWidth(px, containerWidth = 0) {
  const raw = px == null || px === '' ? Number.NaN : Number(px)
  const desired = Number.isFinite(raw) ? raw : DEFAULT_DRAWER_WIDTH
  const total = Number.isFinite(Number(containerWidth)) && Number(containerWidth) > 0
    ? Number(containerWidth)
    : 0
  const maxWidth = total > 0
    ? Math.max(MIN_DRAWER_WIDTH, Math.floor(total - MIN_CHAT_WIDTH))
    : Math.max(MIN_DRAWER_WIDTH, desired)
  return Math.max(MIN_DRAWER_WIDTH, Math.min(maxWidth, Math.round(desired)))
}

/**
 * Computes the next drawer width for keyboard resizing on the vertical
 * separator (`ArrowLeft` widens a right-docked drawer, `ArrowRight` narrows,
 * `Home` jumps to the drawer minimum, `End` jumps to the available maximum).
 */
export function nextDrawerWidthForKey(key, currentWidth, containerWidth = 0, step = KEYBOARD_RESIZE_STEP) {
  const current = clampDrawerWidth(currentWidth, containerWidth)
  const total = Number.isFinite(Number(containerWidth)) && Number(containerWidth) > 0
    ? Number(containerWidth)
    : 1200
  const maxWidth = Math.max(MIN_DRAWER_WIDTH, Math.floor(total - MIN_CHAT_WIDTH))
  if (key === 'ArrowLeft') return clampDrawerWidth(current + step, total)
  if (key === 'ArrowRight') return clampDrawerWidth(current - step, total)
  if (key === 'Home') return MIN_DRAWER_WIDTH
  if (key === 'End') return maxWidth
  return null
}

/**
 * Validates that a `page` artifact iframe strictly enforces opaque-origin
 * sandboxing (only the single `allow-scripts` token, no origin or navigation
 * relaxations) and a CSP that locks down network egress (`connect-src 'none'`).
 */
export function isSafePageFrameProps(props) {
  if (!props || typeof props !== 'object') return false
  const sandboxRaw = String(props.sandbox ?? '').trim()
  const tokens = sandboxRaw
    .split(/\s+/)
    .map((t) => t.trim().toLowerCase())
    .filter(Boolean)
  if (tokens.length !== 1 || tokens[0] !== 'allow-scripts') return false

  const doc = String(props.srcDoc ?? props.csp ?? '')
  if (!/connect-src\s+'none'/i.test(doc)) return false
  return true
}

export function excelColName(index) {
  let n = Math.max(0, Number(index) || 0)
  let out = ''
  while (true) {
    out = String.fromCharCode(65 + (n % 26)) + out
    if (n < 26) break
    n = Math.floor(n / 26) - 1
  }
  return out
}

export function isFormulaCell(value) {
  return typeof value === 'string' && value.trimStart().startsWith('=')
}

/** An agent's SVG as the address of a picture. As a picture it can run no
 *  script, load nothing and style nothing around it, whatever it holds. */
export function svgPicture(raw) {
  let svg = String(raw ?? '').trim()
  // Inside a page an SVG may leave its namespace out; as a file it may not.
  const tag = /<svg\b[^>]*>/i.exec(svg)?.[0]
  if (tag && !/\sxmlns\s*=/.test(tag)) svg = svg.replace(tag, () => tag.replace(/^<svg/i, '<svg xmlns="http://www.w3.org/2000/svg"'))
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`
}

export function extractMarkdownHeadings(markdown) {
  const headings = []
  for (const line of String(markdown ?? '').split('\n')) {
    const m = line.match(/^(#{1,3})\s+(.+)$/)
    if (m) {
      headings.push({ level: m[1].length, text: m[2].trim() })
    }
  }
  return headings
}

export function buildSandboxedPageSrcDoc(content, title = 'Page artifact') {
  const files = content?.files && typeof content.files === 'object' ? content.files : {}
  const entryKey =
    (typeof content?.entry === 'string' && files[content.entry] != null && content.entry) ||
    Object.keys(files).find((k) => k.endsWith('.html')) ||
    Object.keys(files)[0] ||
    ''
  const entryRaw = entryKey ? String(files[entryKey] ?? '') : ''
  const cssParts = Object.entries(files)
    .filter(([k]) => k.endsWith('.css'))
    .map(([, v]) => String(v ?? ''))
    .join('\n')
  const jsParts = Object.entries(files)
    .filter(([k]) => k.endsWith('.js') && k !== entryKey)
    .map(([, v]) => String(v ?? ''))
    .join('\n')

  const safeTitle = String(title ?? 'Page artifact').replace(/[<>&"]/g, '')
  const bridgeScript = `<script>
(function(){
  var port = null;
  var pending = new Map();
  var seq = 0;
  window.addEventListener('message', function(ev){
    if (ev.data && ev.data.type === 'openremote.port.init' && ev.ports && ev.ports[0]) {
      port = ev.ports[0];
      port.onmessage = function(pe){
        var msg = pe.data || {};
        if (msg.id && pending.has(msg.id)) {
          var h = pending.get(msg.id);
          pending.delete(msg.id);
          if (msg.ok) h.resolve(msg.result);
          else h.reject(new Error(msg.error || 'Capability denied'));
        }
      };
      if (typeof window.onOpenRemotePortReady === 'function') window.onOpenRemotePortReady();
    }
  });
  function send(type, payload) {
    return new Promise(function(resolve, reject){
      if (!port) return reject(new Error('Host capability channel not ready'));
      var id = 'cap-' + (++seq);
      pending.set(id, { resolve: resolve, reject: reject });
      port.postMessage(Object.assign({ type: type, id: id }, payload || {}));
    });
  }
  window.openremoteCapabilities = {
    use: function(capability, reason){ return send('capability.use', { capability: capability, reason: reason }); },
    call: function(capability, args){ return send('capability.call', { capability: capability, args: args }); },
    cancel: function(id){ if (port) port.postMessage({ type: 'capability.cancel', id: id }); }
  };
})();
</script>`

  const isFullDoc = /<html[\s>]/i.test(entryRaw)
  const cspMeta = `<meta http-equiv="Content-Security-Policy" content="${PAGE_STRICT_CSP}">`
  if (isFullDoc) {
    const withCsp = entryRaw.replace(/<head([^>]*)>/i, `<head$1>${cspMeta}`)
    return withCsp.includes('</head>')
      ? withCsp.replace('</head>', `${cssParts ? `<style>${cssParts}</style>` : ''}${bridgeScript}</head>`)
      : `${cspMeta}${bridgeScript}${entryRaw}`
  }

  return `<!doctype html>
<html>
<head>
<meta charset="utf-8">
${cspMeta}
<title>${safeTitle}</title>
<style>
  body { margin: 0; padding: 16px; background: #17181b; color: #ededf0; font-family: Inter, system-ui, sans-serif; font-size: 14px; line-height: 1.5; }
  ${cssParts}
</style>
${bridgeScript}
</head>
<body>
${entryRaw || '<p>Empty page artifact.</p>'}
${jsParts ? `<script>${jsParts}</script>` : ''}
</body>
</html>`
}

export function loadPersistedDrawerWidth(containerWidth = 0) {
  try {
    const raw = localStorage.getItem(DRAWER_WIDTH_STORAGE_KEY)
    if (raw == null) return clampDrawerWidth(DEFAULT_DRAWER_WIDTH, containerWidth)
    return clampDrawerWidth(Number(raw), containerWidth)
  } catch {
    return clampDrawerWidth(DEFAULT_DRAWER_WIDTH, containerWidth)
  }
}

export function savePersistedDrawerWidth(px) {
  try {
    localStorage.setItem(DRAWER_WIDTH_STORAGE_KEY, String(Math.round(px)))
    return true
  } catch {
    return false
  }
}

// ---- Sub-renderers for the 6 typed artifact kinds ----

function KindIcon({ kind, size = 14 }) {
  switch (kind) {
    case 'document':
      return <FileText size={size} aria-hidden="true" />
    case 'slides':
      return <PresentationChart size={size} aria-hidden="true" />
    case 'dashboard':
      return <ChartBar size={size} aria-hidden="true" />
    case 'sheet':
      return <Table size={size} aria-hidden="true" />
    case 'diagram':
      return <FlowArrow size={size} aria-hidden="true" />
    case 'page':
      return <Browser size={size} aria-hidden="true" />
    default:
      return <FileText size={size} aria-hidden="true" />
  }
}

function MiniBarChart({ labels = [], series = [] }) {
  const firstSeries = Array.isArray(series) && series[0] ? series[0] : null
  const values = Array.isArray(firstSeries?.values)
    ? firstSeries.values.map((v) => (Number.isFinite(Number(v)) ? Number(v) : 0))
    : []
  if (!labels.length || !values.length) return null
  const maxVal = Math.max(1, ...values.map((v) => Math.abs(v)))
  const width = Math.max(240, labels.length * 56)
  const height = 140
  const barW = Math.max(18, Math.floor((width - 24) / labels.length) - 12)

  return (
    <div className="bs-chart-wrap">
      {firstSeries?.name && <span className="bs-caption bs-muted">{firstSeries.name}</span>}
      <svg className="bs-bar-svg" viewBox={`0 0 ${width} ${height}`} role="img" aria-label={firstSeries?.name || 'Bar chart'}>
        {labels.map((label, i) => {
          const val = values[i] ?? 0
          const barH = Math.max(4, Math.round((Math.abs(val) / maxVal) * 92))
          const x = 14 + i * (barW + 12)
          const y = 108 - barH
          return (
            <g key={`${label}-${i}`}>
              <rect x={x} y={y} width={barW} height={barH} rx="3" className="bs-bar-rect" />
              <text x={x + barW / 2} y={y - 4} textAnchor="middle" className="bs-bar-val">
                {val}
              </text>
              <text x={x + barW / 2} y={126} textAnchor="middle" className="bs-bar-lbl">
                {String(label).slice(0, 8)}
              </text>
            </g>
          )
        })}
      </svg>
    </div>
  )
}

function DocumentRenderer({ content, onPickAnchor }) {
  const markdown = String(content?.markdown ?? '')
  const headings = useMemo(() => extractMarkdownHeadings(markdown), [markdown])
  const html = useMemo(() => renderMarkdown(markdown), [markdown])

  return (
    <div className="bs-art-doc">
      {onPickAnchor && headings.length > 0 && (
        <nav className="bs-doc-outline" aria-label="Document sections">
          {headings.map((h, i) => (
            <button
              key={`${h.text}-${i}`}
              type="button"
              className={`bs-chip bs-doc-h${h.level}`}
              onClick={() => onPickAnchor(`heading:${h.text}`)}
              title="Anchor a comment to this section"
            >
              {h.text}
            </button>
          ))}
        </nav>
      )}
      <div className="bs-doc-body pv" dangerouslySetInnerHTML={{ __html: html }} />
    </div>
  )
}

function SlidesRenderer({ content, onPickAnchor }) {
  const slides = Array.isArray(content?.slides) ? content.slides : []
  const [index, setIndex] = useState(0)
  const safeIndex = Math.min(index, Math.max(0, slides.length - 1))
  const slide = slides[safeIndex] ?? null

  if (!slide) return <p className="bs-empty-line">No slides in this deck.</p>

  return (
    <div className="bs-art-slides">
      <div className="bs-slide-stage">
        <div className="bs-slide-meta">
          <span className="bs-badge bs-badge--muted">{slide.layout ?? 'content'}</span>
          {onPickAnchor ? (
            <button
              type="button"
              className="bs-text-btn"
              onClick={() => onPickAnchor(`slide:${safeIndex + 1}`)}
            >
              Slide {safeIndex + 1} / {slides.length}
            </button>
          ) : <span>Slide {safeIndex + 1} / {slides.length}</span>}
        </div>
        {slide.title && <h3 className="bs-slide-title pv">{slide.title}</h3>}
        {slide.subtitle && <p className="bs-slide-sub pv">{slide.subtitle}</p>}
        {slide.body && <p className="bs-slide-body pv">{slide.body}</p>}
        {Array.isArray(slide.bullets) && slide.bullets.length > 0 && (
          <ul className="bs-slide-bullets">
            {slide.bullets.map((b, i) => (
              <li key={i} className="pv">{String(b)}</li>
            ))}
          </ul>
        )}
        {Array.isArray(slide.metrics) && slide.metrics.length > 0 && (
          <div className="bs-metric-grid">
            {slide.metrics.map((m, i) => (
              <div key={i} className="bs-metric-card">
                <span className="bs-caption bs-muted">{m.label ?? `Metric ${i + 1}`}</span>
                <strong className="bs-metric-value">{String(m.value ?? '')}</strong>
              </div>
            ))}
          </div>
        )}
        {slide.chart && (
          <MiniBarChart labels={slide.chart.labels ?? []} series={slide.chart.series ?? []} />
        )}
      </div>

      <div className="bs-slide-nav">
        <button
          type="button"
          className="bs-btn bs-btn--sm"
          disabled={safeIndex <= 0}
          onClick={() => setIndex((i) => Math.max(0, i - 1))}
        >
          <CaretLeft size={12} aria-hidden="true" />
          Prev
        </button>
        <div className="bs-slide-dots" role="tablist" aria-label="Slides">
          {slides.map((s, i) => (
            <button
              key={s.id ?? i}
              type="button"
              role="tab"
              aria-selected={i === safeIndex}
              className={`bs-seg-btn${i === safeIndex ? ' is-on' : ''}`}
              onClick={() => setIndex(i)}
            >
              {i + 1}
            </button>
          ))}
        </div>
        <button
          type="button"
          className="bs-btn bs-btn--sm"
          disabled={safeIndex >= slides.length - 1}
          onClick={() => setIndex((i) => Math.min(slides.length - 1, i + 1))}
        >
          Next
          <CaretRight size={12} aria-hidden="true" />
        </button>
      </div>

      {slide.notes && (
        <div className="bs-slide-notes">
          <span className="bs-label">Speaker notes</span>
          <p className="pv">{slide.notes}</p>
        </div>
      )}
    </div>
  )
}

function DashboardRenderer({ content, onPickAnchor }) {
  const datasets = content?.datasets && typeof content.datasets === 'object' ? content.datasets : {}
  const widgets = Array.isArray(content?.widgets) ? content.widgets : []
  const datasetEntries = Object.entries(datasets)

  return (
    <div className="bs-art-dashboard">
      <div className="bs-widget-grid">
        {widgets.map((w, idx) => {
          const ds = w.dataset ? datasets[w.dataset] : null
          const dsRows = Array.isArray(ds) ? ds : Array.isArray(ds?.rows) ? ds.rows : []
          const columns = Array.isArray(w.columns)
            ? w.columns
            : Array.isArray(ds?.columns)
              ? ds.columns
              : dsRows[0] && typeof dsRows[0] === 'object' && !Array.isArray(dsRows[0])
                ? Object.keys(dsRows[0])
                : []
          const inferredChart =
            w.chart ??
            (w.kind === 'chart' && dsRows.length > 0 && columns.length >= 2
              ? {
                  labels: dsRows.map((r) => String(Array.isArray(r) ? r[0] : r[columns[0]] ?? '')),
                  series: [
                    {
                      name: columns[1],
                      values: dsRows.map((r) => Number(Array.isArray(r) ? r[1] : r[columns[1]] ?? 0) || 0),
                    },
                  ],
                }
              : null)
          return (
            <article key={w.id ?? idx} className="bs-card bs-widget-card">
              <div className="bs-card-head">
                <strong className="pv">{w.title ?? `Widget ${idx + 1}`}</strong>
                {onPickAnchor && (
                  <button
                    type="button"
                    className="bs-text-btn"
                    onClick={() => onPickAnchor(`widget:${w.id ?? idx + 1}`)}
                  >
                    Comment
                  </button>
                )}
              </div>
              {w.value != null && <div className="bs-metric-value">{String(w.value)}</div>}
              {inferredChart && (
                <MiniBarChart labels={inferredChart.labels ?? []} series={inferredChart.series ?? []} />
              )}
              {dsRows.length > 0 && w.kind !== 'metric' && (
                <div className="bs-table-scroll">
                  <table className="bs-table">
                    {columns.length > 0 && (
                      <thead>
                        <tr>
                          {columns.map((c) => (
                            <th key={c}>{c}</th>
                          ))}
                        </tr>
                      </thead>
                    )}
                    <tbody>
                      {dsRows.slice(0, 20).map((row, rIdx) => (
                        <tr key={rIdx}>
                          {Array.isArray(row)
                            ? row.map((cell, cIdx) => <td key={cIdx} className="pv">{String(cell ?? '')}</td>)
                            : columns.map((c) => <td key={c} className="pv">{String(row?.[c] ?? '')}</td>)}
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </article>
          )
        })}
      </div>

      {widgets.length === 0 && datasetEntries.length === 0 && (
        <p className="bs-empty-line">No widgets or datasets in this dashboard.</p>
      )}
    </div>
  )
}

function SheetRenderer({ content, onPickAnchor }) {
  const sheets = Array.isArray(content?.sheets) ? content.sheets : []
  const [tabIdx, setTabIdx] = useState(0)
  const safeIdx = Math.min(tabIdx, Math.max(0, sheets.length - 1))
  const sheet = sheets[safeIdx] ?? null

  if (!sheet) return <p className="bs-empty-line">No spreadsheet tabs.</p>

  const columns = Array.isArray(sheet.columns) ? sheet.columns : []
  const rows = Array.isArray(sheet.rows) ? sheet.rows : []
  const colCount = Math.max(columns.length, ...rows.map((r) => (Array.isArray(r) ? r.length : 0)), 1)

  return (
    <div className="bs-art-sheet">
      {sheets.length > 1 && (
        <div className="bs-seg" role="tablist" aria-label="Spreadsheet tabs">
          {sheets.map((s, i) => (
            <button
              key={s.name ?? i}
              type="button"
              role="tab"
              aria-selected={i === safeIdx}
              className={`bs-seg-btn${i === safeIdx ? ' is-on' : ''}`}
              onClick={() => setTabIdx(i)}
            >
              {s.name ?? `Sheet ${i + 1}`}
            </button>
          ))}
        </div>
      )}
      <div className="bs-table-scroll">
        <table className="bs-table bs-sheet-table">
          <thead>
            <tr>
              <th className="bs-sheet-corner" aria-label="Row number">#</th>
              {Array.from({ length: colCount }, (_, cIdx) => (
                <th key={cIdx}>
                  <span className="bs-mono bs-muted">{excelColName(cIdx)}</span>
                  {columns[cIdx] ? ` ${columns[cIdx]}` : ''}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((row, rIdx) => {
              const cells = Array.isArray(row) ? row : []
              return (
                <tr key={rIdx}>
                  <td className="bs-sheet-rownum bs-mono">{rIdx + 1}</td>
                  {Array.from({ length: colCount }, (_, cIdx) => {
                    const val = cells[cIdx]
                    const formula = isFormulaCell(val)
                    const ref = `${excelColName(cIdx)}${rIdx + 1}`
                    return (
                      <td
                        key={cIdx}
                        className={formula ? 'bs-sheet-formula' : undefined}
                        onClick={() => onPickAnchor?.(`cell:${sheet.name ?? 'Sheet'}!${ref}`)}
                        title={formula ? `Formula in ${ref}: ${val}` : `Click to anchor comment at ${ref}`}
                      >
                        {formula && <span className="bs-formula-tag">fx</span>}
                        <span className={formula ? 'bs-mono pv' : 'pv'}>
                          {val == null ? '' : String(val)}
                        </span>
                      </td>
                    )
                  })}
                </tr>
              )
            })}
          </tbody>
        </table>
      </div>
    </div>
  )
}

function DiagramRenderer({ content }) {
  const fmt = String(content?.format ?? 'mermaid').toLowerCase()
  const source = String(content?.source ?? '')
  const [showSource, setShowSource] = useState(fmt !== 'svg')
  const [copied, setCopied] = useState(false)
  const picture = useMemo(() => (fmt === 'svg' ? svgPicture(source) : ''), [fmt, source])

  const copySource = async () => {
    try {
      await navigator.clipboard?.writeText(source)
      setCopied(true)
      setTimeout(() => setCopied(false), 2000)
    } catch {
      /* ignore */
    }
  }

  return (
    <div className="bs-art-diagram">
      <div className="bs-section-head">
        <span className="bs-badge bs-badge--muted">{fmt.toUpperCase()}</span>
        <div className="bs-row-actions">
          {fmt === 'svg' && (
            <button
              type="button"
              className="bs-btn bs-btn--sm"
              onClick={() => setShowSource((v) => !v)}
            >
              {showSource ? 'Preview SVG' : 'View source'}
            </button>
          )}
          <button type="button" className="bs-btn bs-btn--sm" onClick={copySource}>
            {copied ? <Check size={12} aria-hidden="true" /> : <Copy size={12} aria-hidden="true" />}
            {copied ? 'Copied' : 'Copy source'}
          </button>
        </div>
      </div>

      {fmt === 'svg' && !showSource ? (
        <div className="bs-svg-stage"><img className="pv" src={picture} alt="Diagram" onError={() => setShowSource(true)} /></div>
      ) : (
        <pre className="bs-code-box pv">{source || 'Empty diagram source.'}</pre>
      )}
    </div>
  )
}

function PageRenderer({ artifactId, title, content }) {
  const iframeRef = useRef(null)
  const portRef = useRef(null)
  const consentedRef = useRef(new Set())
  const [pendingConsent, setPendingConsent] = useState(null)
  const [capLog, setCapLog] = useState([])

  const srcDoc = useMemo(() => buildSandboxedPageSrcDoc(content, title), [content, title])

  const respondCapability = useCallback((id, ok, payload) => {
    try {
      portRef.current?.postMessage(
        ok
          ? { type: 'capability.result', id, ok: true, result: payload }
          : { type: 'capability.result', id, ok: false, error: String(payload ?? 'Denied') },
      )
    } catch {
      /* port closed */
    }
  }, [])

  const attachChannel = useCallback(() => {
    const win = iframeRef.current?.contentWindow
    if (!win || typeof MessageChannel === 'undefined') return
    try {
      portRef.current?.close?.()
    } catch {
      /* ignore */
    }
    const channel = new MessageChannel()
    portRef.current = channel.port1
    channel.port1.onmessage = (event) => {
      const msg = event.data ?? {}
      if (!msg || typeof msg !== 'object') return
      if (msg.type === 'capability.cancel') {
        setPendingConsent((current) => (current?.id === msg.id ? null : current))
        return
      }
      if (msg.type === 'capability.use' || msg.type === 'capability.call') {
        const capName = String(msg.capability ?? 'unknown').trim()
        if (consentedRef.current.has(artifactId)) {
          const result = { granted: true, capability: capName, type: msg.type }
          setCapLog((prev) => [...prev.slice(-9), `${msg.type}: ${capName} (allowed)`])
          respondCapability(msg.id, true, result)
        } else {
          setPendingConsent({
            id: msg.id,
            type: msg.type,
            capability: capName,
            reason: String(msg.reason ?? '').trim(),
          })
        }
      }
    }
    win.postMessage({ type: 'openremote.port.init' }, '*', [channel.port2])
  }, [artifactId, respondCapability])

  useEffect(
    () => () => {
      try {
        portRef.current?.close?.()
      } catch {
        /* ignore */
      }
      portRef.current = null
    },
    [],
  )

  const handleConsentDecision = (allow) => {
    if (!pendingConsent) return
    const req = pendingConsent
    setPendingConsent(null)
    if (allow) {
      consentedRef.current.add(artifactId)
      setCapLog((prev) => [...prev.slice(-9), `${req.type}: ${req.capability} (allowed)`])
      respondCapability(req.id, true, { granted: true, capability: req.capability, type: req.type })
    } else {
      setCapLog((prev) => [...prev.slice(-9), `${req.type}: ${req.capability} (denied)`])
      respondCapability(req.id, false, 'Viewer denied capability access for this artifact.')
    }
  }

  return (
    <div className="bs-art-page">
      {pendingConsent && (
        <div className="bs-consent-banner" role="alertdialog" aria-label="Artifact capability consent">
          <div className="bs-inline-banner-copy">
            <strong>
              <ShieldWarning size={14} aria-hidden="true" /> This page asks to use "{pendingConsent.capability}"
            </strong>
            <span>
              {pendingConsent.reason || 'Allowing grants this page artifact access to host capabilities for this viewing session.'}
            </span>
          </div>
          <div className="bs-row-actions">
            <button
              type="button"
              className="bs-btn bs-btn--primary bs-btn--sm"
              onClick={() => handleConsentDecision(true)}
            >
              Allow for this artifact
            </button>
            <button
              type="button"
              className="bs-btn bs-btn--danger bs-btn--sm"
              onClick={() => handleConsentDecision(false)}
            >
              Deny
            </button>
          </div>
        </div>
      )}

      <iframe
        ref={iframeRef}
        title={title || 'Sandboxed page artifact'}
        className="bs-page-iframe"
        sandbox={PAGE_SANDBOX_ATTR}
        referrerPolicy="no-referrer"
        srcDoc={srcDoc}
        onLoad={attachChannel}
      />

      {capLog.length > 0 && (
        <div className="bs-cap-log">
          <span className="bs-caption bs-muted">Capability channel log</span>
          <ul>
            {capLog.map((line, i) => (
              <li key={i} className="bs-mono">{line}</li>
            ))}
          </ul>
        </div>
      )}
    </div>
  )
}

/** An artifact drawn to be looked at, as a card in a chat shows it: no
 *  comments, and a page gets no channel to the console. */
export function ArtifactView({ meta, content }) {
  switch (meta?.kind) {
    case 'document': return <DocumentRenderer content={content} />
    case 'slides': return <SlidesRenderer content={content} />
    case 'dashboard': return <DashboardRenderer content={content} />
    case 'sheet': return <SheetRenderer content={content} />
    case 'diagram': return <DiagramRenderer content={content} />
    default: return null
  }
}

// ---- Main React component ----

export default function ArtifactPanel({
  standalone = false,
  open = true,
  sessionId = null,
  botId = null,
  initialArtifactId = null,
  onClose = null,
  onSendToBot = null,
} = {}) {
  const consoleState = useConsole()
  const api = consoleState?.api ?? null

  const [artifacts, setArtifacts] = useState([])
  // Whether the list has answered at all: until it has, an empty list is unknown.
  const [listed, setListed] = useState(false)
  const [selectedId, setSelectedId] = useState(initialArtifactId ?? '')
  // The one the user opened themselves. A page picked for them may have to
  // wait for that: once it is drawn it can reach the web.
  const [opened, setOpened] = useState(initialArtifactId ?? '')
  const [onClick, setOnClick] = useState(true)
  const [bundle, setBundle] = useState(null)
  const [versions, setVersions] = useState([])
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState(null)
  const [statusNote, setStatusNote] = useState(null)
  const [picker, setPicker] = useState(null)

  // Comments drawer / section
  const [commentsOpen, setCommentsOpen] = useState(false)
  const [commentAnchor, setCommentAnchor] = useState('general')
  const [commentBody, setCommentBody] = useState('')
  const [commentBusy, setCommentBusy] = useState(false)

  // Resizable drawer width (only used when !standalone)
  const [drawerWidth, setDrawerWidth] = useState(() =>
    loadPersistedDrawerWidth(typeof window !== 'undefined' ? window.innerWidth : 1280),
  )
  const [dragging, setDragging] = useState(false)
  const panelRef = useRef(null)

  // A phone has room for one thing: the artifact opens over the chat as a
  // screen of its own, and back returns to the chat where it was.
  const phone = usePhoneLayout()
  const screen = phone && !standalone && open
  const screenRef = useRef(null)
  const closeComments = () => setCommentsOpen(false)
  const leave = commentsOpen ? closeComments : onClose
  useDialog(screenRef, leave, { open: screen })
  useBack(screen, onClose)
  useBack(screen && commentsOpen, closeComments)

  const measureContainerWidth = () => {
    const parent = panelRef.current?.parentElement
    return parent?.getBoundingClientRect?.().width || (typeof window !== 'undefined' ? window.innerWidth : 1280)
  }

  const loadList = useCallback(async () => {
    if (!api?.ready || typeof api.call !== 'function') {
      setArtifacts([])
      return
    }
    try {
      const qs = botId ? `?bot_id=${encodeURIComponent(botId)}` : ''
      const res = await api.call('GET', `/artifacts${qs}`)
      const list = Array.isArray(res?.artifacts) ? res.artifacts : []
      // Prefer artifacts linked to this session first when docked inside a chat.
      const ordered = sessionId
        ? [...list.filter((a) => a.session_id === sessionId), ...list.filter((a) => a.session_id !== sessionId)]
        : list
      setArtifacts(ordered)
      setListed(true)
      setSelectedId((cur) => {
        // One that was asked for by name may belong to another bot's list.
        if (cur && (cur === initialArtifactId || ordered.some((a) => a.id === cur))) return cur
        return ordered[0]?.id ?? ''
      })
    } catch (err) {
      setError(errorCopy(err))
    }
  }, [api, botId, sessionId, initialArtifactId])

  const loadArtifact = useCallback(
    async (id) => {
      if (!id || !api?.ready || typeof api.call !== 'function') {
        setBundle(null)
        setVersions([])
        return
      }
      setLoading(true)
      setError(null)
      try {
        const [artRes, verRes] = await Promise.all([
          api.call('GET', `/artifacts/${encodeURIComponent(id)}${sessionId ? `?chat=${encodeURIComponent(sessionId)}` : ''}`),
          api.call('GET', `/artifacts/${encodeURIComponent(id)}/versions`),
        ])
        const loaded = artRes?.artifact ?? null
        setOnClick(artRes?.page_on_click !== false)
        setBundle(loaded)
        setVersions(
          Array.isArray(verRes?.versions)
            ? verRes.versions
            : Array.isArray(loaded?.versions)
              ? loaded.versions
              : [],
        )
      } catch (err) {
        setError(errorCopy(err))
      } finally {
        setLoading(false)
      }
    },
    [api, sessionId],
  )

  useEffect(() => {
    if (!standalone && !open) return
    void loadList()
  }, [standalone, open, loadList])

  useEffect(() => {
    if (!standalone && !open) return
    if (selectedId) void loadArtifact(selectedId)
    else {
      setBundle(null)
      setVersions([])
    }
  }, [standalone, open, selectedId, loadArtifact])

  const handlePointerDownResize = (e) => {
    if (standalone) return
    e.preventDefault()
    const target = e.currentTarget
    const startX = e.clientX
    const startWidth = drawerWidth
    const containerWidth = measureContainerWidth()
    target.setPointerCapture?.(e.pointerId)
    setDragging(true)
    let latest = startWidth

    const onMove = (ev) => {
      latest = clampDrawerWidth(startWidth + (startX - ev.clientX), containerWidth)
      setDrawerWidth(latest)
    }
    const onEnd = () => {
      target.removeEventListener('pointermove', onMove)
      target.removeEventListener('pointerup', onEnd)
      target.removeEventListener('pointercancel', onEnd)
      setDragging(false)
      savePersistedDrawerWidth(latest)
    }
    target.addEventListener('pointermove', onMove)
    target.addEventListener('pointerup', onEnd)
    target.addEventListener('pointercancel', onEnd)
  }

  const handleKeyResize = (e) => {
    if (standalone) return
    const containerWidth = measureContainerWidth()
    const next = nextDrawerWidthForKey(e.key, drawerWidth, containerWidth)
    if (next == null) return
    e.preventDefault()
    setDrawerWidth(next)
    savePersistedDrawerWidth(next)
  }

  const handleDoubleClickResize = () => {
    if (standalone) return
    const next = clampDrawerWidth(DEFAULT_DRAWER_WIDTH, measureContainerWidth())
    setDrawerWidth(next)
    savePersistedDrawerWidth(next)
  }

  const handleRestoreVersion = async (versionNum) => {
    if (!bundle?.meta?.id || !api?.ready) return
    setPicker(null)
    setError(null)
    try {
      const res = await api.call(
        'POST',
        `/artifacts/${encodeURIComponent(bundle.meta.id)}/versions/${encodeURIComponent(versionNum)}/restore`,
        { if_version: bundle.meta.current_version },
      )
      if (res?.artifact) {
        setBundle(res.artifact)
        setVersions(res.artifact.versions ?? versions)
      } else {
        await loadArtifact(bundle.meta.id)
      }
      setStatusNote(`Restored v${versionNum}.`)
    } catch (err) {
      setError(errorCopy(err))
    }
  }

  const handleAddComment = async (e) => {
    e.preventDefault()
    if (!bundle?.meta?.id || !commentBody.trim() || !api?.ready || commentBusy) return
    setCommentBusy(true)
    setError(null)
    try {
      await api.call('POST', `/artifacts/${encodeURIComponent(bundle.meta.id)}/comment-threads`, {
        anchor: commentAnchor.trim() || 'general',
        body: commentBody.trim(),
      })
      setCommentBody('')
      setStatusNote('Comment added.')
      await loadArtifact(bundle.meta.id)
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setCommentBusy(false)
    }
  }

  const handleExport = async (format) => {
    if (!bundle?.meta?.id || !api?.ready) return
    setPicker(null)
    setError(null)
    const path = `/artifacts/${encodeURIComponent(bundle.meta.id)}/export?format=${encodeURIComponent(format)}`
    try {
      const slug = String(bundle.meta.title || bundle.meta.id)
        .toLowerCase()
        .replace(/[^a-z0-9]+/g, '-')
        .replace(/^-|-$/g, '') || 'artifact'
      const filename = `${slug}.${format}`
      if (typeof api.fetch === 'function' && api.url) {
        const resp = await api.fetch(`${api.url}${api.prefix ?? ''}${path}`, {
          headers: { Authorization: `Bearer ${api.token}` },
        })
        if (!resp.ok) throw new Error(`Export failed (HTTP ${resp.status})`)
        const blob = await resp.blob()
        const dataUrl = await new Promise((resolve, reject) => {
          const reader = new FileReader()
          reader.onload = () => resolve(String(reader.result ?? ''))
          reader.onerror = () => reject(reader.error ?? new Error('Could not read export data'))
          reader.readAsDataURL(blob)
        })
        const a = document.createElement('a')
        a.href = dataUrl
        a.download = filename
        a.click()
      } else {
        await api.call('GET', path, null, { as: 'text' })
      }
      setStatusNote(`Exported ${filename}.`)
    } catch (err) {
      setError(errorCopy(err))
    }
  }

  const handleQuickCreateSample = async (kind) => {
    if (!api?.ready) return
    setPicker(null)
    setError(null)
    const samples = {
      document: { title: 'Untitled document', content: { markdown: '# Summary\n\nWrite notes here.' } },
      slides: { title: 'Untitled deck', content: { slides: [{ layout: 'title', title: 'Overview', subtitle: 'Draft slide deck' }] } },
      dashboard: {
        title: 'Untitled dashboard',
        content: {
          datasets: { summary: [{ label: 'Ready', value: 1 }] },
          widgets: [{ id: 'w1', title: 'Overview', kind: 'chart', dataset: 'summary' }],
        },
      },
      sheet: {
        title: 'Untitled sheet',
        content: { sheets: [{ name: 'Sheet1', columns: ['Item', 'Amount'], rows: [['Subtotal', 10], ['Total', '=SUM(B2:B2)']] }] },
      },
      diagram: { title: 'Untitled diagram', content: { format: 'mermaid', source: 'graph LR\n  Start --> Done' } },
      page: { title: 'Untitled page', content: { entry: 'index.html', files: { 'index.html': '<h2>Interactive preview</h2><p>Sandboxed page artifact.</p>' } } },
    }
    const sample = samples[kind] ?? samples.document
    try {
      const res = await api.call('POST', '/artifacts', {
        kind,
        title: sample.title,
        bot_id: botId || null,
        session_id: sessionId || null,
        content: sample.content,
      })
      const created = res?.artifact
      await loadList()
      if (created?.meta?.id) setSelectedId(created.meta.id)
      setStatusNote(`Created ${kind} artifact.`)
    } catch (err) {
      setError(errorCopy(err))
    }
  }

  if (!standalone && !open) return null

  const meta = bundle?.meta ?? null
  const threads = Array.isArray(bundle?.comment_threads) ? bundle.comment_threads : []

  const artifactMenu = picker?.kind === 'artifact' && (
    <PickerMenu
      label="Artifact"
      portal
      hideSearch={artifacts.length < 6}
      items={artifacts.map((a) => ({
        id: a.id,
        name: a.title || a.id,
        detail: `${a.kind} - v${a.current_version ?? 1}`,
      }))}
      groups={null}
      selectedId={selectedId}
      opener={picker.opener}
      onChoose={(id) => {
        setOpened(id)
        setSelectedId(id)
        setPicker(null)
      }}
      onClose={() => setPicker(null)}
    />
  )

  const versionMenu = picker?.kind === 'version' && (
    <PickerMenu
      label="Artifact versions"
      portal
      wide
      hideSearch
      items={versions
        .slice()
        .reverse()
        .map((v) => ({
          id: String(v.version),
          name: `v${v.version}${v.version === meta?.current_version ? ' (current)' : ' - Restore'}`,
          detail: v.summary || v.author_id,
        }))}
      groups={null}
      selectedId={String(meta?.current_version)}
      opener={picker.opener}
      onChoose={(vStr) => {
        const num = Number(vStr)
        if (num && num !== meta?.current_version) void handleRestoreVersion(num)
        else setPicker(null)
      }}
      onClose={() => setPicker(null)}
    />
  )

  const exportMenu = picker?.kind === 'export' && (
    <PickerMenu
      label="Export format"
      portal
      hideSearch
      align="right"
      items={EXPORT_FORMATS.map((f) => ({ id: f.id, name: f.label }))}
      groups={null}
      selectedId=""
      opener={picker.opener}
      onChoose={handleExport}
      onClose={() => setPicker(null)}
    />
  )

  const screenHead = screen && (
    <header className="dv-modal-head bs-art-screen-head">
      <button type="button" className="dv-modal-close screen-back" aria-label="Back" onClick={leave}><CaretLeft /></button>
      <h2 className="dv-modal-title pv">{commentsOpen ? 'Comments' : (meta?.title ?? 'Artifacts')}</h2>
      {!commentsOpen && (meta || artifacts.length > 1) && (
        <button
          type="button"
          className="dv-modal-close"
          aria-label="Artifact actions"
          aria-haspopup="menu"
          aria-expanded={picker != null}
          onClick={(e) => setPicker(picker ? null : { kind: 'more', opener: e.currentTarget })}
        >
          <DotsThree weight="bold" />
        </button>
      )}
      {picker?.kind === 'more' && (
        <PickerMenu
          label="Artifact actions"
          presentation="actions"
          portal
          hideSearch
          align="right"
          items={[
            meta && { id: 'comments', name: threads.length > 0 ? `Comments (${threads.length})` : 'Comments' },
            meta && versions.length > 0 && { id: 'version', name: `Versions (v${meta.current_version})` },
            meta && { id: 'export', name: 'Export' },
            artifacts.length > 1 && { id: 'artifact', name: 'Other artifacts' },
          ].filter(Boolean)}
          groups={null}
          selectedId=""
          opener={picker.opener}
          onChoose={(kind) => {
            if (kind === 'comments') setCommentsOpen(true)
            setPicker(kind === 'comments' ? null : { kind, opener: picker.opener })
          }}
          onClose={() => setPicker(null)}
        />
      )}
      {artifactMenu}
      {versionMenu}
      {exportMenu}
    </header>
  )

  const canvasBody = (
    <div className="bs-art-shell">
      {screenHead || <header className="bs-art-head">
        <div className="bs-art-title-group">
          <SidebarSimple size={15} aria-hidden="true" />
          {artifacts.length > 0 ? (
            <>
              <button
                type="button"
                className="bs-btn bs-btn--sm"
                data-picker="art-select"
                aria-haspopup="listbox"
                aria-expanded={picker?.kind === 'artifact'}
                onClick={(e) =>
                  setPicker(picker?.kind === 'artifact' ? null : { kind: 'artifact', opener: e.currentTarget })
                }
              >
                {meta && <KindIcon kind={meta.kind} size={13} />}
                <span className="pv">{meta?.title ?? 'Select artifact'}</span>
                <CaretDown size={12} aria-hidden="true" />
              </button>
              {artifactMenu}
            </>
          ) : (
            <strong className="bs-art-heading">Artifacts</strong>
          )}
          {meta && <span className="bs-caption bs-muted">{ARTIFACT_KINDS.find((k) => k.id === meta.kind)?.label ?? meta.kind}</span>}
        </div>

        <div className="bs-art-actions">
          {standalone && (
            <>
              <button
                type="button"
                className="bs-btn bs-btn--sm"
                data-picker="art-new"
                aria-haspopup="listbox"
                aria-expanded={picker?.kind === 'new'}
                disabled={!api?.ready}
                onClick={(e) =>
                  setPicker(picker?.kind === 'new' ? null : { kind: 'new', opener: e.currentTarget })
                }
              >
                <Plus size={12} aria-hidden="true" />
                New
              </button>
              {picker?.kind === 'new' && (
                <PickerMenu
                  label="New artifact kind"
                  portal
                  hideSearch
                  items={ARTIFACT_KINDS.map((k) => ({ id: k.id, name: k.label }))}
                  groups={null}
                  selectedId=""
                  opener={picker.opener}
                  onChoose={handleQuickCreateSample}
                  onClose={() => setPicker(null)}
                />
              )}
            </>
          )}

          {meta && versions.length > 0 && (
            <>
              <button
                type="button"
                className="bs-btn bs-btn--sm"
                data-picker="art-version"
                aria-haspopup="listbox"
                aria-expanded={picker?.kind === 'version'}
                onClick={(e) =>
                  setPicker(picker?.kind === 'version' ? null : { kind: 'version', opener: e.currentTarget })
                }
              >
                <ClockCounterClockwise size={12} aria-hidden="true" />
                <span>v{meta.current_version}</span>
                <CaretDown size={11} aria-hidden="true" />
              </button>
              {versionMenu}
            </>
          )}

          {meta && (
            <button
              type="button"
              className={`bs-btn bs-btn--sm${commentsOpen ? ' is-on' : ''}`}
              aria-pressed={commentsOpen}
              onClick={() => setCommentsOpen((v) => !v)}
            >
              <ChatText size={12} aria-hidden="true" />
              <span>Comments</span>
              {threads.length > 0 && <span className="bs-count">{threads.length}</span>}
            </button>
          )}

          {meta && (
            <>
              <button
                type="button"
                className="bs-btn bs-btn--sm"
                data-picker="art-export"
                aria-haspopup="listbox"
                aria-expanded={picker?.kind === 'export'}
                onClick={(e) =>
                  setPicker(picker?.kind === 'export' ? null : { kind: 'export', opener: e.currentTarget })
                }
              >
                <DownloadSimple size={12} aria-hidden="true" />
                Export
              </button>
              {exportMenu}
            </>
          )}

          {!standalone && onClose && (
            <button
              type="button"
              className="bs-icon-btn"
              aria-label="Close artifact canvas"
              title="Close canvas"
              onClick={onClose}
            >
              <X size={14} aria-hidden="true" />
            </button>
          )}
        </div>
      </header>}

      {(error || statusNote) && (
        <div className="bs-art-banner">
          {error ? (
            <p className="bs-inline-error" role="alert">{error}</p>
          ) : (
            <div className="bs-toast" role="status">
              <span className="bs-toast-text">{statusNote}</span>
              <button
                type="button"
                className="bs-icon-btn"
                aria-label="Dismiss artifact status"
                onClick={() => setStatusNote(null)}
              >
                <X size={12} aria-hidden="true" />
              </button>
            </div>
          )}
        </div>
      )}

      <div className="bs-art-content">
        {loading ? (
          <p className="bs-empty-line">Loading artifact...</p>
        ) : !bundle || !meta ? (
          // Said only once the list answered empty: next to a load error the
          // banner above speaks, and "none yet" would be a guess.
          listed && artifacts.length === 0 && (
            <div className="bs-empty-box">
              <FileText size={18} aria-hidden="true" />
              <p>
                No artifacts yet. Ask a Bot to draft a document, deck, dashboard, spreadsheet, diagram, or interactive page.
              </p>
            </div>
          )
        ) : meta.kind === 'document' ? (
          <DocumentRenderer
            content={bundle.content}
            onPickAnchor={(anchor) => {
              setCommentAnchor(anchor)
              setCommentsOpen(true)
            }}
          />
        ) : meta.kind === 'slides' ? (
          <SlidesRenderer
            content={bundle.content}
            onPickAnchor={(anchor) => {
              setCommentAnchor(anchor)
              setCommentsOpen(true)
            }}
          />
        ) : meta.kind === 'dashboard' ? (
          <DashboardRenderer
            content={bundle.content}
            onPickAnchor={(anchor) => {
              setCommentAnchor(anchor)
              setCommentsOpen(true)
            }}
          />
        ) : meta.kind === 'sheet' ? (
          <SheetRenderer
            content={bundle.content}
            onPickAnchor={(anchor) => {
              setCommentAnchor(anchor)
              setCommentsOpen(true)
            }}
          />
        ) : meta.kind === 'diagram' ? (
          <DiagramRenderer content={bundle.content} />
        ) : onClick && opened !== meta.id ? (
          <div className="bs-art-unopened">
            <p className="bs-empty-line">This page can use the internet once it is open.</p>
            <button type="button" className="bs-btn" onClick={() => setOpened(meta.id)}>Open page</button>
          </div>
        ) : (
          <PageRenderer artifactId={meta.id} title={meta.title} content={bundle.content} />
        )}
      </div>

      {commentsOpen && meta && (
        <section className="bs-comments-panel" aria-label="Artifact comments">
          <div className="bs-section-head">
            <h3>Comments</h3>
            <button
              type="button"
              className="bs-icon-btn"
              aria-label="Close comments"
              onClick={() => setCommentsOpen(false)}
            >
              <X size={13} aria-hidden="true" />
            </button>
          </div>

          <form className="bs-comment-form" onSubmit={handleAddComment}>
            <input
              type="text"
              className="bs-input bs-input--sm bs-mono"
              value={commentAnchor}
              onChange={(e) => setCommentAnchor(e.target.value)}
              placeholder="Anchor (e.g. slide:2, cell:B4, heading:Summary)"
              aria-label="Comment anchor"
            />
            <textarea
              className="bs-textarea"
              rows={2}
              value={commentBody}
              onChange={(e) => setCommentBody(e.target.value)}
              placeholder="Leave a note for yourself or the Bot..."
              aria-label="Comment text"
            />
            <div className="bs-row-actions">
              <button
                type="submit"
                className="bs-btn bs-btn--primary bs-btn--sm"
                disabled={!commentBody.trim() || commentBusy}
              >
                Add comment
              </button>
              {onSendToBot && commentBody.trim() && (
                <button
                  type="button"
                  className="bs-btn bs-btn--sm"
                  onClick={() => {
                    onSendToBot(`Regarding artifact "${meta.title}" (${commentAnchor || 'general'}): ${commentBody.trim()}`)
                    setStatusNote('Sent comment to Bot composer.')
                  }}
                >
                  <PaperPlaneTilt size={12} aria-hidden="true" />
                  Send to Bot
                </button>
              )}
            </div>
          </form>

          {threads.length === 0 ? (
            <p className="bs-empty-line">No anchored comments yet.</p>
          ) : (
            <div className="bs-list">
              {threads.map((thread) => {
                const first = thread.comments?.[0]
                return (
                  <article key={thread.id} className="bs-row bs-row--compact">
                    <div className="bs-row-main">
                      <span className="bs-badge bs-badge--muted bs-mono">{thread.anchor}</span>
                      <p className="bs-row-sub pv">{first?.body ?? ''}</p>
                    </div>
                    {onSendToBot && first?.body && (
                      <button
                        type="button"
                        className="bs-btn bs-btn--sm"
                        onClick={() => {
                          onSendToBot(`Regarding artifact "${meta.title}" (${thread.anchor}): ${first.body}`)
                          setStatusNote('Sent comment to Bot composer.')
                        }}
                      >
                        <PaperPlaneTilt size={12} aria-hidden="true" />
                        Send to Bot
                      </button>
                    )}
                  </article>
                )
              })}
            </div>
          )}
        </section>
      )}
    </div>
  )

  if (standalone) {
    return (
      <div className="bs-page-view">
        <div className="bs-page bs-page--wide">
          <header className="bs-page-head" data-page-head="">
            <div>
              <h1>Artifacts</h1>
              <p className="bs-muted">
                Versioned documents, slide decks, dashboards, spreadsheets, diagrams, and sandboxed interactive pages.
              </p>
            </div>
          </header>
          <div className="bs-standalone-canvas">{canvasBody}</div>
        </div>
      </div>
    )
  }

  if (screen) {
    return createPortal(
      <div className="dv-modal-backdrop">
        <div
          className="dv-modal bs-art-screen"
          data-phone-screen=""
          ref={screenRef}
          tabIndex={-1}
          role="dialog"
          aria-modal="true"
          aria-label={meta?.title ?? 'Artifacts'}
          data-comments={commentsOpen || undefined}
        >
          {canvasBody}
        </div>
      </div>,
      document.body,
    )
  }

  return (
    <div
      ref={panelRef}
      className={`bs-art-drawer-wrap${dragging ? ' is-dragging' : ''}`}
      style={{ width: `${drawerWidth}px` }}
    >
      <div
        className="bs-resize-handle"
        role="separator"
        aria-orientation="vertical"
        aria-label="Resize artifact canvas"
        aria-valuemin={MIN_DRAWER_WIDTH}
        aria-valuenow={drawerWidth}
        tabIndex={0}
        title="Drag to resize - double-click to reset width - Arrow keys adjust width"
        onPointerDown={handlePointerDownResize}
        onDoubleClick={handleDoubleClickResize}
        onKeyDown={handleKeyResize}
      />
      <aside className="bs-art-drawer" aria-label="Artifact canvas">
        {canvasBody}
      </aside>
    </div>
  )
}
