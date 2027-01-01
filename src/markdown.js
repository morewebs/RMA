// Markdown for agent messages - the shapes harnesses actually emit:
// headings, fenced code, tables, nested ordered/unordered lists, task
// lists, blockquotes, strikethrough, inline code/bold/italic, http(s)
// links (titled and bare), images-as-links, horizontal rules, hard breaks,
// and math (inline $…$ and display $$…$$) through KaTeX - the same engine
// GitHub uses, bundled locally, no network calls. Escaped first so nothing
// raw ever renders - agent output is untrusted input; we render only
// shapes we built or KaTeX's own output.
//
// Deliberately not rendered, by design: raw HTML (stays inert),
// footnotes, definition lists, mermaid.

import katex from 'katex'
import { streamingMathCandidates } from './streaming-math.js'
import { webLinkTarget } from './platform.js'
import { isSource, sameAddress, siteOf } from './chat-sources.js'

const ESCAPE = {
  '&': '&amp;',
  '<': '&lt;',
  '>': '&gt;',
  '"': '&quot;',
}

function escapeHtml(text) {
  return String(text ?? '').replace(/[&<>"]/g, (c) => ESCAPE[c])
}

function displayMathHtml(lines, { closed, live = false }) {
  const tex = lines.join('\n')
  const render = (source) => {
    try {
      const html = katex.renderToString(source, { displayMode: true, throwOnError: !closed })
      return `<div class="md-math-block" dir="ltr">${html}</div>`
    } catch {
      return null
    }
  }
  const exact = render(tex)
  if (exact) return exact
  if (live && !closed) {
    for (const preview of streamingMathCandidates(tex)) {
      const html = render(preview)
      if (html) return html
    }
  }
  return `<pre class="md-pre" dir="ltr"><code>${escapeHtml(tex)}</code></pre>`
}

/// A safe href: http(s) only - javascript:, data:, and everything else
/// never render as links. Every link shape the renderer emits goes
/// through here, so the rule holds even if a URL regex widens later.
// Codex puts a visualization reference on its own line. Keep the JSON out
// of inline Markdown, including while the last line is still arriving.
const VISUALIZE = '\uE200visualize\uE202'
function visualizationHtml(line, { live, files }) {
  if (live && VISUALIZE.startsWith(line)) return ''
  if (!line.startsWith(VISUALIZE)) return null
  if (!line.includes('\uE201')) return live ? '' : null
  if (!line.endsWith('\uE201')) return null

  let path
  try {
    path = JSON.parse(line.slice(VISUALIZE.length, -1))?.path
  } catch {
    return null
  }
  // Only an absolute path on the executor, never a URL or network share.
  if (typeof path !== 'string' || !/^(?:[a-z]:[\\/]|\/(?![\\/]))[^\x00-\x1f]+\.html?$/i.test(path)) return null
  const name = escapeHtml(path.split(/[\\/]/).pop())
  if (live || !files) return `<p dir="auto"><span class="md-ref" title="${escapeHtml(path)}">${name}</span></p>`
  return `<button type="button" class="cm-line-item" data-visualization="${escapeHtml(path)}"><span class="cm-name pv" dir="auto">${name}</span><span class="cm-quiet">Open preview</span></button>`
}

/// A path, as an agent writes one to point at a file: a drive letter
/// (C:/x), a rooted or relative path, a UNC share. No URL scheme - the one
/// letter before the colon of a drive is not one.
function isPathAddress(address) {
  return !/^[a-z][a-z0-9+.-]+:/i.test(address)
}

/// The path in a file:/// address of this computer, or null. Antigravity
/// points at every file this way.
function filePath(address) {
  const path = /^file:\/\/(\/.+)$/i.exec(address)?.[1].replace(/%20/g, ' ')
  return path ? path.replace(/^\/(?=[a-z]:)/i, '') : null
}

function safeHref(url) {
  return /^https?:\/\//i.test(url) ? url : null
}

const UNESCAPE = { '&amp;': '&', '&lt;': '<', '&gt;': '>', '&quot;': '"' }
const unescapeHtml = (text) => text.replace(/&(?:amp|lt|gt|quot);/g, (entity) => UNESCAPE[entity])

/// A picture as an agent writes one, web or local. The daemon reads the same
/// shape (`embeds` in media.rs), so both name a file by the same words.
const PICTURE = /!\[([^\]]*)\]\((?:&lt;([^\n]*?)&gt;|([^)\s]+))(?:\s+&quot;[^&]*&quot;)?\)/g

/// The place a picture's card is drawn in. While the reply arrives, and for a
/// file the daemon did not keep, it is the picture's own words.
function pictureHtml(match, alt, address, rich, whole, at) {
  const words = alt || address
  // A badge, a picture inside a link: the link is the point, so it stays one.
  if (whole[at - 1] === '[' && whole.startsWith('](', at + match.length)) return words
  if (safeHref(address)) {
    return rich.live ? `<span class="md-picture-words">${words}</span>`
      : `<span class="md-media" data-picture="${address}" data-alt="${alt}"></span>`
  }
  if (filePath(address) == null && !isPathAddress(address)) return match
  if (rich.live) {
    const said = `<span class="md-picture-words">${words}</span>`
    // Only a picture's card has a size known before the file is read.
    return /\.(png|jpe?g|gif|webp)$/i.test(address) ? `<span class="md-media is-coming">${said}</span>` : said
  }
  const kept = (rich.media ?? []).findIndex((media) => media.source === unescapeHtml(address))
  if (kept >= 0) return `<span class="md-media" data-media="${kept}"></span>`
  return `<span class="md-ref" title="${address}">${words}</span>`
}

const ENDS_IN_PLACE = /<span class="md-media[^<]*(?:<span class="md-picture-words">[^<]*<\/span>)?<\/span>\s*$/

/// A picture's place ends its own line; a break after it would draw an empty one.
function joinLines(lines) {
  return lines.map((line, i) => (i === 0 ? '' : ENDS_IN_PLACE.test(lines[i - 1]) ? '\n' : '<br />') + line).join('')
}

/// Pictures still arriving, one to a line, take the grid they will settle in.
const COMING = /^\s*<span class="md-media is-coming">/
function paragraph(lines) {
  const grid = lines.length > 1 && lines.every((line) => COMING.test(line) && ENDS_IN_PLACE.test(line))
  return grid ? `<p class="cm-tiles" data-count="${Math.min(lines.length, 3)}">${lines.join('')}</p>` : `<p dir="auto">${joinLines(lines)}</p>`
}

/// A web link. In a settled reply it ends in a mark where its source's number
/// goes; the numbers are given once the whole reply is read, in its order.
function webLink(href, label, rich, dir = '') {
  const link = (mark = '', cite = '') =>
    `<a class="md-link" href="${href}" target="${webLinkTarget}" rel="noopener noreferrer"${dir}${cite}>${label}${mark}</a>`
  const url = rich.sources && unescapeHtml(href)
  if (!url || !isSource(url)) return link()
  rich.cited.push(url)
  const mark = `\u0002${rich.cited.length - 1}\u0002`
  return link(mark, ` data-cite="${mark}"`)
}

/// Give each source its number, in the order the reply names them. The words
/// have a span of their own, so the underline stops where they do.
function numberSources(html, rich) {
  const numbers = new Map()
  const numberOf = (index) => {
    const url = rich.cited[Number(index)]
    const key = sameAddress(url)
    if (!numbers.has(key)) {
      numbers.set(key, numbers.size + 1)
      rich.sources.push({ number: numbers.size, url, site: siteOf(url) })
    }
    return numbers.get(key)
  }
  return html.replace(/data-cite="\u0002(\d+)\u0002">([^\u0002]*)\u0002\d+\u0002/g, (_, index, label) => {
    const number = numberOf(index)
    return `data-cite="${number}"><span class="md-cited">${label}</span><span class="md-cite" dir="ltr">${number}</span>`
  })
}

// Each block is read in the direction of its own first letter (dir="auto").
// Code, math and bare addresses are left to right, and an element with a `dir`
// of its own does not decide its block's: a Persian sentence that opens with
// `npm test` is still Persian.

/// Inline: `code`, **bold**, *italic*, ~~strike~~, [text](url "title"),
/// ![alt](url) (as a link), bare http(s) URLs, $math$. Code spans and
/// math are extracted first so nothing inside them is touched - KaTeX
/// gets the raw source, everything else gets the escaped form.
///
/// `rich` is what the page around the reply can do (see renderMarkdown): with
/// it, a picture is a place its card is drawn in, a file opens its preview,
/// and a web link carries its source number.
function inline(text, rich = {}) {
  const codes = []
  const maths = []
  let out = escapeHtml(text)
  // Stash code spans so later passes can't mangle their contents.
  out = out.replace(/`([^`]+)`/g, (_, code) => {
    codes.push(code)
    return `\u0000${codes.length - 1}\u0000`
  })
  // Finished tags sit out the later passes too: an address in an attribute
  // is not one to style or link again.
  const kept = []
  const keep = (html) => `\u0003${kept.push(html) - 1}\u0003`
  // What each picture's place says, for one that stands in a link's words:
  // a button has no place inside a link.
  const placed = new Map()
  const asWords = (label) => label.replace(/\u0003(\d+)\u0003/g, (mark, i) => placed.get(Number(i)) ?? mark)
  if (rich.pictures) {
    out = out.replace(PICTURE, (match, alt, angled, bare, at) => {
      const address = angled ?? bare
      if (address.includes('\u0000')) return match
      const words = alt.replace(/\u0000(\d+)\u0000/g, (_, i) => codes[Number(i)])
      const drawn = pictureHtml(match, words, address, rich, out, at)
      if (!drawn.startsWith('<')) return drawn
      placed.set(kept.length, words || address)
      return keep(drawn)
    })
  }
  // Inline math: $…$ - only when the content actually looks like TeX (a
  // backslash, superscript, subscript, or brace). "$5 and $10" is prose,
  // never math. The usual TeX-in-markdown rules apply too: the opening $ has
  // a non-space after it, the closing $ a non-space before it and no digit
  // after it, so two shell variables in one line ("$_.IPAddress ... $_.Name")
  // are not a formula, and "${" is shell, not TeX. KaTeX renders the raw
  // source; a parse error keeps the original as plain text.
  out = out.replace(/(?<![\\$])\$(?![\s{])([^$\n]*[\\^_{}][^$\n]*?)(?<=\S)\$(?![$\d])/g, (m, tex) => {
    try {
      maths.push(`<span dir="ltr">${katex.renderToString(tex, { throwOnError: false })}</span>`)
      return `\u0001${maths.length - 1}\u0001`
    } catch {
      return m
    }
  })
  out = out.replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>')
  out = out.replace(/(^|[^*])\*([^*]+)\*(?!\*)/g, '$1<em>$2</em>')
  out = out.replace(/~~([^~]+)~~/g, '<s>$1</s>')
  // Images render as their alt text linked - no inline <img>, the source
  // stays the renderer's own shapes. The title is escaped-quote form by
  // now. The URL rides through safeHref: the http(s)-only rule is
  // enforced on the way out, so a widened regex can never emit a
  // non-web href (an unsafe match stays escaped plain text).
  out = out.replace(
    /!\[([^\]]*)\]\((https?:\/\/[^)\s]+)(?:\s+&quot;[^&]*&quot;)?\)/g,
    (match, alt, url) => {
      const href = safeHref(url)
      return href == null
        ? match
        : keep(`<a class="md-link" href="${href}" target="${webLinkTarget}" rel="noopener noreferrer">${alt}</a>`)
    },
  )
  // Links, optional title in the parens - parsed before autolinking so a
  // titled link's URL isn't autolinked inside its own parens. The address may
  // sit in angle brackets (a path with spaces). Same safeHref gate on the way
  // out: a web address links; anything else (a file the agent points at, a
  // relative path) is a reference - its label reads in place, the address on
  // hover, and nothing here opens it, so no raw `[label](path)` shows.
  out = out.replace(
    /(?<!!)\[([^\]]+)\]\((?:&lt;([^\n]*?)&gt;|([^)\s]+))(?:\s+&quot;[^&]*&quot;)?\)/g,
    (match, words, angled, bare) => {
      const label = asWords(words)
      const address = angled ?? bare
      const href = safeHref(address)
      if (href != null) return keep(webLink(href, label, rich))
      // Only a path is a reference. An address with any other scheme
      // (javascript:, data:) stays as the text it was, in plain view.
      const path = filePath(address) ?? (isPathAddress(address) ? address : null)
      if (!path) return match
      if (rich.files && !path.startsWith('#')) {
        // Not a <button>: that is one block, and these words wrap with the
        // sentence they are in.
        return keep(`<span role="button" tabindex="0" class="md-ref" data-file="${path}" title="${path}">${label}</span>`)
      }
      return keep(`<span class="md-ref" title="${path}">${label}</span>`)
    },
  )
  // Bare http(s) URLs autolink - trailing sentence punctuation stays out
  // of the href. Links made above are kept aside, so none is linked twice.
  // safeHref gates this pass too.
  out = out.replace(
    /(https?:\/\/[^\s<\u0003]+?)([.,;:!?)\]]*)(?=[\s<\u0003]|$)/g,
    (match, url, trail) => {
      const href = safeHref(url)
      return href == null
        ? match
        : `${webLink(href, url, rich, ' dir="ltr"')}${trail}`
    },
  )
  // A link's label may itself hold something kept, hence more than one pass.
  for (let depth = 0; depth < 4 && out.includes('\u0003'); depth += 1) out = out.replace(/\u0003(\d+)\u0003/g, (_, i) => kept[Number(i)] ?? '')
  // Restore the code spans, escaped, wrapped; then the math.
  out = out.replace(/\u0000(\d+)\u0000/g, (_, i) =>
    `<code class="md-code" dir="ltr">${codes[Number(i)]}</code>`,
  )
  out = out.replace(/\u0001(\d+)\u0001/g, (_, i) => maths[Number(i)] ?? '')
  return out
}

/// Split a table row into cells. A backslash-escaped pipe doesn't split.
function splitRow(line) {
  const cells = []
  let cur = ''
  for (let i = 0; i < line.length; i++) {
    const c = line[i]
    if (c === '\\' && line[i + 1] === '|') {
      cur += '|'
      i++
    } else if (c === '|') {
      cells.push(cur)
      cur = ''
    } else {
      cur += c
    }
  }
  cells.push(cur)
  // Strip the flanking pipes if present.
  if (cells.length > 1 && cells[0].trim() === '') cells.shift()
  if (cells.length > 0 && cells[cells.length - 1].trim() === '') cells.pop()
  return cells.map((c) => c.trim())
}

/// The delimiter row of a table: pipes, optional spaces, optional
/// colons (left/center/right alignment markers), at least one dash run.
function isTableDivider(line) {
  const cells = splitRow(line)
  if (cells.length < 1) return false
  return cells.every((c) => /^:?-{2,}:?$/.test(c)) && cells.length > 0
}

const ALIGN = {
  ':-': 'left',
  '-:': 'right',
  ':-:': 'center',
}

function cellAlign(cell) {
  const m = cell.match(/^(?::?)(-{2,})(:?)$/) ?? cell.match(/^(:?)(-{2,})(:?)$/)
  if (!m) return null
  const left = cell.startsWith(':')
  const right = cell.endsWith(':')
  if (left && right) return 'center'
  if (right) return 'right'
  if (left) return 'left'
  return null
}

/// One list item's content and depth: indentation (every 2-3 spaces is a
/// level), ordered-ness, the marker text.
function parseListItem(line) {
  const m = line.match(/^(\s*)([-*+*]|\d+[.)])\s+(.*)$/)
  if (!m) return null
  const depth = Math.floor(m[1].replace(/\t/g, '  ').length / 2)
  const ordered = /\d/.test(m[2])
  const task = m[3].match(/^\[([ xX])\]\s+(.*)$/)
  return {
    depth,
    ordered,
    text: task ? task[2] : m[3],
    checked: task ? task[1] !== ' ' : null,
  }
}

// Phosphor's copy and check, drawn here because this markup is not React's.
const COPY_CODE = '<button type="button" class="md-copy" data-copy-code aria-label="Copy code" title="Copy code">' +
  '<svg class="md-copy-sheets" viewBox="0 0 256 256" aria-hidden="true"><path d="M216,32H88a8,8,0,0,0-8,8V80H40a8,8,0,0,0-8,8V216a8,8,0,0,0,8,8H168a8,8,0,0,0,8-8V176h40a8,8,0,0,0,8-8V40A8,8,0,0,0,216,32ZM160,208H48V96H160Zm48-48H176V88a8,8,0,0,0-8-8H96V48H208Z"/></svg>' +
  '<svg class="md-copy-check" viewBox="0 0 256 256" aria-hidden="true"><path d="M229.66,77.66l-128,128a8,8,0,0,1-11.32,0l-56-56a8,8,0,0,1,11.32-11.32L96,188.69,218.34,66.34a8,8,0,0,1,11.32,11.32Z"/></svg></button>'

/// A fenced block, with a copy button beside the code where the page takes
/// its clicks (ReplyTools.jsx).
function codeBlock(lines, copy) {
  const pre = `<pre class="md-pre" dir="ltr"><code>${escapeHtml(lines.join('\n'))}</code></pre>`
  return copy ? `<div class="md-pre-box">${pre}${COPY_CODE}</div>` : pre
}

/// Render a markdown string to an HTML fragment. Blank lines separate
/// blocks; a fence left open at the end still shows its code (a streaming
/// reply may be mid-fence).
///
/// What the page around a reply can do beyond text:
///   pictures  draw places for picture cards (`data-media`, `data-picture`)
///   media     the files the daemon kept for this reply, by `source`
///   files     make a file reference a button (`data-file`)
///   sources   an array to fill with the web pages the reply cites
export function renderMarkdown(text, { live = false, copy = false, pictures = false, media = null, files = false, sources = null } = {}) {
  const rich = { live, pictures, media, files, sources: live ? null : sources, cited: [] }
  // A harness that echoes a file hands us whatever the editor wrote, and
  // an editor may open with a UTF-8 byte order mark. Left in place the
  // mark rides on the first line, where the heading, fence and table
  // patterns are anchored to column zero, so an echoed "# Title" prints as
  // literal text with its hash. Strip it once, at the input, rather than
  // teaching every pattern to expect it.
  const src = String(text ?? '').replace(/^\uFEFF/, '').replace(/[\u0000-\u0003]/g, '')
  const lines = src.split('\n')
  const out = []
  let fence = null
  let buffer = [] // paragraph lines
  let listStack = [] // open list depths, for <ul>/<ol> nesting
  let table = null // { align: [..], rows: [[..]] }
  let displayMath = null // the $$…$$ block's lines, until its closer

  const closeLists = () => {
    while (listStack.length > 0) {
      out.push(listStack.pop() === 'ol' ? '</ol>' : '</ul>')
    }
  }

  const flushParagraph = () => {
    if (buffer.length > 0) {
      // A lone run of 3+ dashes/asterisks mid-paragraph is a rule, not text.
      if (buffer.length === 1 && /^\s*([-*_])(\s*\1){2,}\s*$/.test(buffer[0].raw ?? '')) {
        out.push('<hr class="md-hr" />')
      } else {
        out.push(paragraph(buffer.map((l) => l.html)))
      }
      buffer = []
    }
  }

  const flushTable = () => {
    if (table != null) {
      const head = table.rows[0]
      const body = table.rows.slice(1)
      let html = '<div class="md-table-wrap"><table class="md-table"><thead><tr>'
      head.forEach((cell, i) => {
        const a = table.align[i]
        html += `<th dir="auto"${a ? ` style="text-align:${a}"` : ''}>${inline(cell, rich)}</th>`
      })
      html += '</tr></thead>'
      if (body.length > 0) {
        html += '<tbody>'
        body.forEach((row) => {
          html += '<tr>'
          row.forEach((cell, i) => {
            const a = table.align[i]
            html += `<td dir="auto"${a ? ` style="text-align:${a}"` : ''}>${inline(cell, rich)}</td>`
          })
          html += '</tr>'
        })
        html += '</tbody>'
      }
      html += '</table></div>'
      out.push(html)
      table = null
    }
  }

  const flushAll = () => {
    flushParagraph()
    closeLists()
    flushTable()
  }

  for (const line of lines) {
    // ── display math: $$ opens, $$ closes, everything between is TeX ──
    if (displayMath != null) {
      if (/^\s*\$\$\s*$/.test(line)) {
        out.push(displayMathHtml(displayMath, { closed: true }))
        displayMath = null
      } else {
        displayMath.push(line)
      }
      continue
    }
    if (/^\s*\$\$\s*$/.test(line)) {
      flushAll()
      displayMath = []
      continue
    }

    // ── fenced code ──
    const fenceMatch = line.match(/^\s*```(.*)$/)
    if (fenceMatch) {
      if (fence == null) {
        flushAll()
        fence = { lines: [] }
      } else {
        out.push(codeBlock(fence.lines, copy))
        fence = null
      }
      continue
    }
    if (fence != null) {
      fence.lines.push(line)
      continue
    }

    if (line.includes('\uE200')) {
      const visualization = visualizationHtml(line.trim(), rich)
      if (visualization != null) {
        flushAll()
        out.push(visualization)
        continue
      }
    }

    // ── table rows ──
    if (/^\s*\|/.test(line)) {
      const cells = splitRow(line.trim())
      if (table != null) {
        // A second delimiter row after the header is malformed; treat as body.
        table.rows.push(cells)
      } else if (buffer.length > 0 && isTableDivider(line)) {
        // The previous buffered line was the header.
        const header = buffer.pop()
        flushParagraph()
        table = { align: cells.map(cellAlign), rows: [splitRow(header.raw)] }
      } else {
        // A table starts only right after its header line. If we're not in
        // one, hold the line as a paragraph candidate (it may be the header).
        buffer.push({ raw: line.trim(), html: inline(line.trim(), rich) })
      }
      continue
    }
    if (table != null) {
      // A non-pipe line closes the table.
      flushTable()
    }

    // ── blank line ──
    if (line.trim() === '') {
      flushParagraph()
      closeLists()
      continue
    }

    // ── heading ──
    const heading = line.match(/^(#{1,4})\s+(.*)$/)
    if (heading) {
      flushAll()
      const level = heading[1].length
      out.push(`<p class="md-h${level}" dir="auto">${inline(heading[2], rich)}</p>`)
      continue
    }

    // ── horizontal rule ──
    if (/^\s*([-*_])(\s*\1){2,}\s*$/.test(line)) {
      flushAll()
      out.push('<hr class="md-hr" />')
      continue
    }

    // ── blockquote ── (strip every level of > markers, keep the text)
    const quote = line.match(/^\s*((?:>\s?)+)(.*)$/)
    if (quote) {
      flushAll()
      out.push(`<blockquote class="md-quote" dir="auto">${inline(quote[2], rich)}</blockquote>`)
      continue
    }

    // ── list item ──
    const item = parseListItem(line)
    if (item) {
      flushParagraph()
      const tag = item.ordered ? 'ol' : 'ul'
      // The stack holds one entry per open nesting level; an item at depth
      // d wants the stack exactly d+1 deep (0-indexed depth → 1-indexed
      // stack). Close deeper lists, or a same-depth list of the other kind.
      while (listStack.length > item.depth + 1) {
        out.push(listStack.pop() === 'ol' ? '</ol>' : '</ul>')
      }
      if (listStack.length === item.depth + 1 && listStack[item.depth] !== tag) {
        out.push(listStack.pop() === 'ol' ? '</ol>' : '</ul>')
      }
      while (listStack.length < item.depth + 1) {
        out.push(`<${tag}>`)
        listStack.push(tag)
      }
      const checkbox = item.checked != null
        ? `<span class="md-task${item.checked ? ' done' : ''}">${item.checked ? '✓' : '○'}</span>`
        : ''
      out.push(`<li dir="auto">${checkbox}${inline(item.text, rich)}</li>`)
      continue
    }

    // ── plain text: a paragraph line (may be a table header next) ──
    // A trailing backslash is a hard break; the join supplies the <br />.
    const raw = line.trim().replace(/\\$/, '')
    buffer.push({ raw, html: inline(raw, rich) })
  }

  // A stream that ends mid-fence still shows its code so far; mid-$$ its
  // math so far (a stream may be cut inside a formula).
  if (fence != null) {
    out.push(codeBlock(fence.lines, copy))
  }
  if (displayMath != null && displayMath.length > 0) {
    out.push(displayMathHtml(displayMath, { closed: false, live }))
  }
  flushAll()
  const html = out.join('')
  return rich.cited.length ? numberSources(html, rich) : html
}
