import assert from 'node:assert/strict'
import test from 'node:test'
import { renderMarkdown } from './markdown.js'

test('prose paragraphs render escaped, blank lines split them', () => {
  const html = renderMarkdown('Compare <div> & "quotes" please.\n\nSecond paragraph.')
  assert.match(html, /Compare &lt;div&gt; &amp; &quot;quotes&quot; please\./)
  assert.ok(html.includes('Second paragraph.'))
  assert.ok(!html.includes('<div>'), 'raw html never survives')
})

test('fenced code blocks render as pre, content escaped, mid-fence streams too', () => {
  const html = renderMarkdown('Before.\n```rust\nlet x = 1 < 2;\n```\nAfter.')
  assert.ok(html.includes('<pre class="md-pre" dir="ltr"><code>let x = 1 &lt; 2;</code></pre>'), 'escaped code inside pre')
  assert.ok(html.includes('Before.') && html.includes('After.'))

  // A stream cut off inside the fence still shows its code.
  const cut = renderMarkdown('Working:\n```js\nconst a = 1')
  assert.match(cut, /<pre class="md-pre" dir="ltr"><code>const a = 1<\/code><\/pre>/)
})

test('inline shapes: code, bold, italic, safe links only', () => {
  const html = renderMarkdown('Use `npm test` for **all** the *suites*.')
  assert.match(html, /<code class="md-code" dir="ltr">npm test<\/code>/)
  assert.match(html, /<strong>all<\/strong>/)
  assert.match(html, /<em>suites<\/em>/)

  const linked = renderMarkdown('See [docs](https://example.com) now.')
  assert.match(linked, /<a class="md-link" href="https:\/\/example\.com"/)

  // javascript: and data: URLs never become links.
  const hostile = renderMarkdown('See [evil](javascript:alert(1)) now.')
  assert.ok(!hostile.includes('href="javascript:'), 'script URLs stay inert')
  assert.ok(hostile.includes('javascript:alert(1)'), 'the text itself survives, escaped')
})

test('headings and bullets render in the paragraph family', () => {
  const html = renderMarkdown('# Title\n\n- one\n- two\n\nDone.')
  assert.match(html, /<p class="md-h1" dir="auto">Title<\/p>/)
  assert.match(html, /<ul><li dir="auto">one<\/li><li dir="auto">two<\/li><\/ul>/)
  assert.ok(html.includes('Done.'))
})

test('a UTF-8 BOM on the first line does not swallow the heading it opens', () => {
  // A harness echoing a file passes along whatever the editor wrote, and
  // Obsidian and Windows editors open a file with a byte order mark. The
  // mark, not the hash, then sits at column zero.
  const html = renderMarkdown('\uFEFF# White Coffee Shop Website Design\n\n## Intent\n\nCopy.')
  assert.match(html, /<p class="md-h1" dir="auto">White Coffee Shop Website Design<\/p>/)
  assert.match(html, /<p class="md-h2" dir="auto">Intent<\/p>/)
  assert.ok(!html.includes('\uFEFF'), 'the mark does not survive into the text')
  assert.ok(!html.includes('# White Coffee'), 'no literal hash is left on the title')
})

test('tables render with alignment and escaped pipes survive', () => {
  const html = renderMarkdown(
    '| Syntax | Notes | Priority |\n' +
    '|:-------|:-----:|---------:|\n' +
    '| `code` | ✅ | 1 |\n' +
    '| a \\| b | works\\|here | 2 |',
  )
  assert.match(html, /<table class="md-table">/)
  assert.match(html, /<th dir="auto" style="text-align:left">Syntax<\/th>/)
  assert.match(html, /<th dir="auto" style="text-align:center">Notes<\/th>/)
  assert.match(html, /<th dir="auto" style="text-align:right">Priority<\/th>/)
  assert.ok(html.includes('<code class="md-code" dir="ltr">code</code>'), 'inline code in cells')
  // The escaped pipe stays one cell with a literal | - backslash
  // consumed, cell not split.
  assert.match(html, /<td[^>]*>a \| b<\/td>/)
  assert.match(html, /<td[^>]*>works\|here<\/td>/)
  // A stray pipe line with no header above stays paragraph text.
  const stray = renderMarkdown('nothing above\n| not | a | table |')
  assert.ok(!stray.includes('<table'), 'no header + delimiter = not a table')
})

test('nested lists nest, ordered and unordered mix, tasks check', () => {
  const html = renderMarkdown(
    '1. Ordered parent\n' +
    '   - [ ] Unchecked task\n' +
    '   - [x] Checked task\n' +
    '     1. Deep ordered item\n' +
    '2. Second ordered item\n',
  )
  assert.match(html, /<ol><li dir="auto">Ordered parent<\/li>/)
  // The unordered sublist opens inside the ordered item's scope.
  assert.match(html, /<ul><li dir="auto"><span class="md-task">○<\/span>Unchecked task<\/li>/)
  assert.match(html, /<li dir="auto"><span class="md-task done">✓<\/span>Checked task<\/li>/)
  assert.match(html, /<ol><li dir="auto">Deep ordered item<\/li><\/ol>/)
  assert.match(html, /<li dir="auto">Second ordered item<\/li><\/ol>/)
})

test('strikethrough, titled links, bare URLs, images-as-links, rules, blockquotes', () => {
  const html = renderMarkdown(
    '~~struck~~ and [titled](https://example.com "hover") and https://example.com bare\n\n' +
    '![alt text](https://example.com/cat.png)\n\n---\n\n> a quoted line',
  )
  assert.match(html, /<s>struck<\/s>/)
  assert.match(html, /<a class="md-link" href="https:\/\/example\.com" target="_blank" rel="noopener noreferrer">titled<\/a>/)
  assert.match(html, />https:\/\/example\.com<\/a>/, 'bare URL autolinks')
  assert.match(html, /<a[^>]*>alt text<\/a>/, 'an image renders as its alt text linked')
  assert.match(html, /<hr class="md-hr" \/>/)
  assert.match(html, /<blockquote class="md-quote" dir="auto">a quoted line<\/blockquote>/)
})

test('javascript: and data: URLs never link, code spans protect their contents', () => {
  const hostile = renderMarkdown('[evil](javascript:alert(1)) and [data](data:text/plain,x)')
  assert.ok(!hostile.includes('href="javascript:'), 'script URLs stay inert')
  assert.ok(!hostile.includes('href="data:'), 'data URLs stay inert')

  const code = renderMarkdown('`**not bold** and https://example.com`')
  assert.match(code, /<code class="md-code" dir="ltr">\*\*not bold\*\* and https:\/\/example\.com<\/code>/, 'code spans untouched')
})

test('every href the renderer emits starts with http(s)://', () => {
  // The whole link zoo in one input: if any shape ever emits a non-web
  // href (a widened regex, a new scheme, an img path), this fails - the
  // http(s)-only rule lives in safeHref, on the way out.
  const html = renderMarkdown(
    '[link](https://a.example/x) and ![img](https://b.example/i.png "hover") ' +
    'and https://c.example/auto bare and [evil](javascript:alert(1)) ' +
    'and [data](data:text/plain,x) and ![bad](data:image/svg+xml,1) ' +
    'and [proto-rel](//example.com) too',
  )
  const hrefs = [...html.matchAll(/href="([^"]*)"/g)].map((m) => m[1])
  assert.ok(hrefs.length >= 3, 'the renderer did emit links')
  for (const href of hrefs) {
    assert.match(href, /^https?:\/\//, `non-web href emitted: ${href}`)
  }
})

test('math renders through KaTeX - inline, display, and dollars stay prose', () => {
  // Inline math with real TeX content.
  const inlineMath = renderMarkdown('The value $e^{i\pi} + 1 = 0$ holds.')
  assert.ok(inlineMath.includes('katex'), 'inline math renders')
  assert.ok(!inlineMath.includes('$e^{'), 'the delimiters are consumed')

  // Display math, the real transcript formula's shape.
  const display = renderMarkdown(['$$', String.raw`\text{hop}(d) = \arg\max_{p \in \text{table}} |p|`, '$$'].join('\n'))
  assert.ok(display.includes('md-math-block'), 'display math gets its block')
  assert.ok(display.includes('katex-display'), 'KaTeX display mode')

  // Dollar amounts are never math - no TeX-shaped content between them.
  const price = renderMarkdown('That costs $5 and $10 total.')
  assert.ok(!price.includes('katex'), 'prices stay prose')
  assert.ok(price.includes('$5 and $10'), 'the dollars survive')

  // A mid-formula stream cut still shows its math so far.
  const cut = renderMarkdown(['$$', String.raw`x = \frac{1}{2}`].join('\n'))
  assert.match(cut, /class="katex-display"/, 'a valid formula renders before the closing $$ arrives')
  assert.doesNotMatch(cut, /katex-error/)

  // Code spans protect their dollars from the math pass.
  const code = renderMarkdown('`$not math$`')
  assert.ok(!code.includes('katex'), 'code spans beat math')
})

test('streamed fractions show the numbers as they arrive, before either brace closes', () => {
  const stream = (tex) => renderMarkdown(`$$\n${tex}`, { live: true })
  const numerator = stream(String.raw`x = \frac{12`)
  assert.match(numerator, /<mfrac><mn>12<\/mn><mrow><\/mrow><\/mfrac>/)
  const denominator = stream(String.raw`x = \frac{12}{34`)
  assert.match(denominator, /<mfrac><mn>12<\/mn><mn>34<\/mn><\/mfrac>/)
  // Neither a half-written command nor half a closing delimiter should
  // replace readable math with a TeX error or a code block.
  assert.match(stream(String.raw`x = \fra`), /<mi>x<\/mi><mo>=<\/mo>/)
  const closed = String.raw`x = \frac{12}{34}`
  assert.equal(stream(`${closed}\n$`), stream(closed))
  assert.equal(renderMarkdown(`$$\n${closed}\n$$`, { live: true }), stream(closed))
})

test('an aligned block stays typeset through an incomplete radical and end command', () => {
  const complete = '$$\nx = 1\n$$\n\nNext:\n'
  const second = [String.raw`\begin{aligned}`, String.raw`x &= \sqrt{3} \\`, String.raw`y &= x^{12}`, String.raw`\end{aligned}`].join('\n')
  const stream = (tex) => renderMarkdown(`${complete}$$\n${tex}`, { live: true })
  for (let i = 1; i < second.length; i++) {
    const prefix = second.slice(0, i)
    assert.doesNotMatch(stream(prefix), /katex-error|#cc0000/, `stream prefix: ${prefix}`)
  }
  const radical = stream([String.raw`\begin{aligned}`, String.raw`x &= \sqrt{3`].join('\n'))
  assert.match(radical, /<msqrt><mn>3<\/mn><\/msqrt>/)
  const ending = stream(second.slice(0, -3))
  assert.match(ending, /<msup><mi>x<\/mi><mn>12<\/mn><\/msup>/)
  assert.equal((ending.match(/class="katex-display"/g) ?? []).length, 2)
})

test('stopped or unsupported math keeps its original source rather than a repaired preview', () => {
  const incomplete = ['$$', String.raw`x = \frac{12}{34`].join('\n')
  assert.match(renderMarkdown(incomplete, { live: true }), /<mfrac>/)
  const stopped = renderMarkdown(incomplete)
  assert.doesNotMatch(stopped, /<mfrac>|katex-error/)
  assert.ok(stopped.includes(String.raw`x = \frac{12}{34`))

  const unsupported = ['$$', String.raw`x = \notARealTexCommand{12} <b>&`].join('\n')
  const pending = renderMarkdown(unsupported, { live: true })
  assert.doesNotMatch(pending, /<b>|katex-error|#cc0000/)
  assert.ok(pending.includes('&lt;b&gt;&amp;'))
})

test('display math escapes unfinished input and still reports a closed syntax error', () => {
  const source = ['$$', String.raw`\frac{1}{<b>&`].join('\n')
  const pending = renderMarkdown(source)
  assert.doesNotMatch(pending, /katex-error|<b>/)
  assert.ok(pending.includes('&lt;b&gt;&amp;'))
  assert.match(renderMarkdown(`${source}\n$$`), /katex-error/)
})

test('shell code in prose is not typeset as math', () => {
  // Two shell variables on one line used to read as one formula, because the
  // text between the dollars held an underscore.
  const powershell = renderMarkdown("Where-Object { $_.IPAddress -notlike '169.254.*' -and $_.AddressState -eq 'Preferred' }")
  assert.ok(!powershell.includes('katex'), 'two $_ are not a formula')
  assert.ok(powershell.includes('$_.IPAddress'), 'the words are all there')
  const bash = renderMarkdown('NET="${ME%.*}.$(( ${ME##*.} / 4 * 4 ))"')
  assert.ok(!bash.includes('katex'), '${...} is shell')
  // Real formulas still render, including with a subscript.
  assert.ok(renderMarkdown('so $a_i + b_i$ holds').includes('katex'))
  assert.ok(renderMarkdown('so $\\frac{1}{2}$ holds').includes('katex'))
  // The opening dollar needs a non-space after it, the closing one a non-space before it.
  assert.ok(!renderMarkdown('so $ a_i + b_i $ holds').includes('katex'))
})

test('a link to a file reads as its label with the path on hover, never as raw markdown', () => {
  const html = renderMarkdown('See [Incident record and rollback](<C:/Users/me/My Docs/472-peak-traffic.md>) for the record.')
  assert.ok(!html.includes('[Incident'), 'the markdown syntax is consumed')
  assert.ok(!html.includes('](')) 
  assert.ok(html.includes('>Incident record and rollback</span>'), 'the label reads in place')
  assert.ok(html.includes('title="C:/Users/me/My Docs/472-peak-traffic.md"'), 'the path is on hover')
  assert.ok(!html.includes('href='), 'a local path is never a link')
  // A bare relative path, with a title, the same way.
  const rel = renderMarkdown('[the spec](docs/spec.md "Open it")')
  assert.ok(rel.includes('>the spec</span>') && !rel.includes('href='))
})

test('a file address reads as the file it points at, and never links', () => {
  const html = renderMarkdown('See [a.txt](file:///C:/Users/me/My%20Docs/a.txt) and [b](file:///home/me/b.txt#L3).')
  assert.ok(html.includes('<span class="md-ref" title="C:/Users/me/My Docs/a.txt">a.txt</span>'), html)
  assert.ok(html.includes('<span class="md-ref" title="/home/me/b.txt#L3">b</span>'), html)
  assert.ok(!html.includes('href=') && !html.includes('file:'))
  // Nothing in the address can leave the title it is put in.
  assert.ok(!renderMarkdown('[a](file:///C:/x%22onclick=alert(1))').includes('"onclick'))
})

test('web links still link, with or without angle brackets, and nothing unsafe becomes one', () => {
  assert.ok(renderMarkdown('[site](https://example.com/a)').includes('href="https://example.com/a"'))
  assert.ok(renderMarkdown('[site](<https://example.com/a b>)').includes('href="https://example.com/a b"'))
  // Any other scheme stays the text it was, in plain view, and never links.
  for (const hostile of ['[click](javascript:alert(1))', '[click](data:text/html,x)', '[click](file://host/x.md)']) {
    const out = renderMarkdown(hostile)
    assert.ok(!out.includes('href='), `${hostile} is never a link`)
    assert.ok(!out.includes('md-ref'), `${hostile} is not read as a path`)
    assert.ok(out.includes('[click]('), `${hostile} stays visible`)
  }
  // An image keeps its own rule: no stray "!" in front of a label.
  assert.ok(!renderMarkdown('![shot](docs/shot.png)').includes('class="md-ref"'))
})

test('each block takes the direction of its own words, and code stays left to right', () => {
  const html = renderMarkdown('سلام\n\nHello\n\n## عنوان\n\n- مورد\n- item\n\n> نقل\n\n| نام | Size |\n|---|---|\n| کتاب | 2 |\n\n```\nکد\n```')
  assert.match(html, /<p dir="auto">سلام<\/p><p dir="auto">Hello<\/p>/)
  assert.match(html, /<p class="md-h2" dir="auto">عنوان<\/p>/)
  assert.match(html, /<li dir="auto">مورد<\/li><li dir="auto">item<\/li>/)
  assert.match(html, /<blockquote class="md-quote" dir="auto">نقل/)
  assert.match(html, /<th dir="auto">نام<\/th>/)
  assert.match(html, /<td dir="auto">کتاب<\/td>/)
  assert.match(html, /<pre class="md-pre" dir="ltr"><code>کد/)
  // Inside a sentence they have a direction of their own, so they do not decide it.
  assert.match(renderMarkdown('`npm test` را اجرا کن'), /<p dir="auto"><code class="md-code" dir="ltr">npm test<\/code>/)
  assert.match(renderMarkdown('https://example.com را ببین'), /dir="ltr">https:\/\/example\.com<\/a>/)
  assert.equal(renderMarkdown('سلام', { live: true }), renderMarkdown('سلام'), 'the same while it is written')
})

const picture = (source) => ({ blob: 'b', mime: 'image/png', name: source, size: 1, source })

test('a picture is a place its tile is drawn in, only where the page can fill it', () => {
  const text = '![The board](out/board.png)'
  assert.equal(renderMarkdown(text, { pictures: true, media: [picture('out/board.png')] }), '<p dir="auto"><span class="md-media" data-media="0"></span></p>')
  assert.match(renderMarkdown(text, { pictures: true, media: [] }), /<span class="md-ref" title="out\/board\.png">The board<\/span>/, 'a file the daemon did not keep is its own words')
  assert.doesNotMatch(renderMarkdown(text), /md-media/)
  const web = renderMarkdown('![A chart](https://example.com/c.png)', { pictures: true })
  assert.equal(web, '<p dir="auto"><span class="md-media" data-picture="https://example.com/c.png" data-alt="A chart"></span></p>')
})

test('a picture address cannot leave its attribute or carry another scheme', () => {
  const rich = { pictures: true, files: true, sources: [] }
  for (const address of ['javascript:alert(1)', 'data:image/svg+xml,x', 'vbscript:x']) {
    const html = renderMarkdown(`![x](${address}) [y](${address})`, rich)
    assert.doesNotMatch(html, /<a |<button|data-picture|data-media/, address)
  }
  const html = renderMarkdown('![a"b*c*](https://example.com/*x*_"onload=1.png)', rich)
  assert.doesNotMatch(html, /<em>|<a |" ?onload/)
  assert.doesNotMatch(html, /[\u0000-\u0003]/)
})

test('pictures on lines of their own leave no empty line between them', () => {
  const html = renderMarkdown('![a](a.png)\n![b](b.png)\nWords\nmore', { pictures: true, media: [picture('a.png'), picture('b.png')] })
  assert.equal(html, '<p dir="auto"><span class="md-media" data-media="0"></span>\n<span class="md-media" data-media="1"></span>\nWords<br />more</p>')
})

test('pictures arriving together take the grid they settle in', () => {
  const html = renderMarkdown('![a](a.png)\n![b](b.png)', { live: true, pictures: true })
  assert.match(html, /^<p class="cm-tiles" data-count="2">(<span class="md-media is-coming">.*?<\/span><\/span>){2}<\/p>$/)
  assert.doesNotMatch(renderMarkdown('![a](a.png)\nwords', { live: true, pictures: true }), /cm-tiles/)
})

test('a picture in a link\'s words is words: a button has no place in a link', () => {
  const html = renderMarkdown('[see ![the plan](https://a.com/p.png) here](https://b.com/)', { pictures: true })
  assert.doesNotMatch(html, /data-picture/)
  assert.match(html, /<a class="md-link" href="https:\/\/b\.com\/"[^>]*>see the plan here<\/a>/)
})

test('a long paragraph is joined in one pass', () => {
  const text = Array.from({ length: 5000 }, (_, i) => `line ${i}`).join('\n')
  const started = performance.now()
  assert.equal(renderMarkdown(text, { live: true, pictures: true }).match(/<br \/>/g).length, 4999)
  assert.ok(performance.now() - started < 2000)
})

test('while a reply arrives a picture keeps room and a sound keeps only its words', () => {
  assert.match(renderMarkdown('![a](a.png)', { live: true, pictures: true }), /md-media is-coming/)
  assert.doesNotMatch(renderMarkdown('![a](a.mp3)', { live: true, pictures: true }), /is-coming/)
})

test('a file reference opens a preview only where there is a folder to read', () => {
  assert.match(renderMarkdown('[the app](src/app.js:42)', { files: true }), /<span role="button" tabindex="0" class="md-ref" data-file="src\/app\.js:42"/)
  assert.doesNotMatch(renderMarkdown('[the app](src/app.js:42)'), /role="button"/)
})

const visualize = (path, mode) => `\uE200visualize\uE202${JSON.stringify({ path, mode })}\uE201`

test('a Codex visualization on its own line opens the HTML preview, not the file editor', () => {
  const path = 'C:/Users/me/work/iran-cpu-topology.html'
  const html = renderMarkdown(['قبل', visualize(path), 'بعد'].join('\n'), { files: true })
  assert.ok(html.includes('data-visualization="' + path + '"'))
  assert.match(html, /قبل.*<button .*dir="auto">iran-cpu-topology\.html<\/span>.*<\/button>.*بعد/s)
  assert.doesNotMatch(html, /[\uE200-\uE202]|data-file=/)
  const wide = renderMarkdown(visualize('C:\\a & b\\plot.html', 'wide'), { files: true })
  assert.ok(wide.includes('data-visualization="C:\\a &amp; b\\plot.html"'))
})

test('streaming and folderless replies never expose a visualization payload or a dead button', () => {
  const ref = visualize('/work/plot.html')
  for (let i = 1; i < ref.length; i++) {
    assert.equal(renderMarkdown(ref.slice(0, i), { live: true }), '')
  }
  for (const options of [{}, { live: true, files: true }]) {
    const html = renderMarkdown(ref, options)
    assert.match(html, /plot\.html/)
    assert.doesNotMatch(html, /[\uE200-\uE202]|<button/)
  }
})

test('visualizations respect code, escape filenames and accept only local HTML paths', () => {
  const ref = visualize('/work/chart.html')
  for (const text of ['```\n' + ref + '\n```', '`' + ref + '`']) {
    const html = renderMarkdown(text, { files: true })
    assert.match(html, /\uE200visualize/)
    assert.doesNotMatch(html, /data-visualization/)
  }
  const escaped = renderMarkdown(visualize('/work/"><img src=x>.html'), { files: true })
  assert.doesNotMatch(escaped, /<img/)
  assert.match(escaped, /&quot;&gt;&lt;img src=x&gt;\.html/)
  for (const bad of ['https://example.org/a.html', '//host/a.html', '/work/data.txt', 42]) {
    assert.doesNotMatch(renderMarkdown(visualize(bad), { files: true }), /data-visualization|<button/)
  }
  assert.doesNotMatch(renderMarkdown('\uE200visualize\uE202{bad}\uE201', { files: true }), /<button/)
})

test('sources are numbered in reading order, a repeated page once', () => {
  const sources = []
  const html = renderMarkdown('See [one](https://a.com/x), [two](https://b.com/y), [again](https://www.a.com/x#part) and http://localhost:3000.', { sources })
  assert.deepEqual(sources.map(({ number, site }) => [number, site]), [[1, 'a.com'], [2, 'b.com']])
  assert.deepEqual([...html.matchAll(/data-cite="(\d+)"/g)].map((m) => m[1]), ['1', '2', '1'])
  assert.match(html, /data-cite="1"><span class="md-cited">one<\/span><span class="md-cite" dir="ltr">1<\/span><\/a>/)
  assert.doesNotMatch(html, /[\u0000-\u0003]/)
})

test('a link in code is not a source, nor is any while the reply arrives', () => {
  const sources = []
  renderMarkdown('`https://a.com/x`\n\n```\nhttps://b.com\n```', { sources })
  assert.deepEqual(sources, [])
  assert.doesNotMatch(renderMarkdown('[one](https://a.com/x)', { live: true, sources }), /data-cite/)
  assert.deepEqual(sources, [])
})
