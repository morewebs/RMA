// The preset chips are a browser surface: their behaviour is a row of
// buttons inside NewChat.jsx, which this suite cannot render (there is no
// test renderer in this repo). So the wiring is pinned the way the other
// wiring tests here pin it - the expression that makes the behaviour
// possible has to be present, and the rules it calls are unit tested in
// presets.test.js. The one CSS rule is pinned too, because the ghost look
// is a design decision, not a preference: a filled pill row would be a
// regression.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'

const source = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')
const newchat = source('NewChat.jsx')
const css = source('newchat.css')

test('the chips row sits under the chatbox, and the destination row sits above it, as real buttons', () => {
  // The chips live under the box, not inside it: the row stays outside the
  // composer so it cannot crowd the pickers. Project and machine sit above
  // the box, where the setup's destination belongs.
  const box = newchat.indexOf('className={`nc-box')
  const textarea = newchat.indexOf('placeholder="Describe the task"')
  const above = newchat.indexOf('<div className="nc-above">')
  const below = newchat.indexOf('className="nc-below"')
  const under = newchat.indexOf('<div className="nc-under">')
  const underBlock = newchat.slice(under, newchat.indexOf('className="nc-update-slot"'))
  const presets = underBlock.indexOf('{!phone && presetsRow}')
  assert.ok(newchat.includes('const presetsRow = ('), 'the row is its own value')
  assert.ok(box > 0 && textarea > box, 'the box still holds the textarea')
  assert.ok(above > 0 && below > above && box > below, 'the destination row sits above the box')
  assert.ok(under > box, 'the under row renders after the box')
  assert.ok(presets > 0, 'the chips render in the row under the box')
  assert.doesNotMatch(underBlock, /className="nc-below"/, 'the destination row is not under the box')
  assert.doesNotMatch(newchat.slice(box, under), /className="nc-presets"/, 'the box does not hold the chips')
  assert.match(css, /\.nc-above \{[^}]*grid-row: 2/, 'the destination row gets the row above the box')
  assert.match(css, /\.nc-box \{[^}]*grid-row: 3/, 'the box follows it')
  assert.match(css, /\.nc-under \{[^}]*grid-row: 4/, 'with the chips row beneath')
  assert.match(css, /\.nc-presets-bar \{[^}]*display: flex/, 'the bar holds the chips and Save chip')
  assert.match(css, /\.nc-presets \{[^}]*flex-wrap: nowrap/, 'the chips stay on one line')
  assert.match(css, /\.nc-presets \{[^}]*overflow-x: auto/, 'and scroll sideways instead of wrapping')
  const bar = newchat.slice(newchat.indexOf('const presetsRow = ('), newchat.indexOf('const permissionPicker'))
  const row = bar.slice(bar.indexOf('className="nc-presets"'))
  const saveAt = row.indexOf('{savePreset}')
  const closeAt = row.indexOf('</div>')
  assert.ok(saveAt > 0 && saveAt < closeAt, 'Save setup is the last button inside the scrolling row')
  assert.doesNotMatch(css, /\.nc-presets-bar > :is\(\.nc-preset-save/, 'Save setup is not pinned outside the row')
  assert.doesNotMatch(newchat, /nc-page-head/, 'the top page row is gone')
  assert.match(newchat, /className="nc-presets-bar" role="group" aria-label="Saved setups"/)
  assert.match(newchat, /<button[\s\S]{0,120}className={`nc-preset/)
  // A mouse wheel only has a vertical delta; over the one-line row it moves the
  // chips sideways instead of scrolling the page.
  assert.match(newchat, /list\.addEventListener\('wheel', onWheel, \{ passive: false \}\)/)
  assert.match(newchat, /requestAnimationFrame\(tick\)/, 'the wheel scroll is eased with animation frames')
  assert.match(newchat, /prefers-reduced-motion: reduce[\s\S]{0,120}data-reduce-motion/, 'and reduced motion skips it')
  assert.match(newchat, /event\.preventDefault\(\)/)
})

test('the Save button names the setup and is renamed in place, one step', () => {
  assert.match(newchat, />\s*Save this setup\s*</)
  assert.match(css, /\.nc-preset-save \{[^}]*border: 1px solid color-mix\(in srgb, var\(--accent\)/, 'Save setup is a real button, not plain text')
  assert.match(newchat, /className="nc-presets-bar"[\s\S]*\{savePreset\}[\s\S]*?\)\r?\n\r?\n  const permissionPicker/)
  const destinationBlock = newchat.slice(
    newchat.indexOf('role="group" aria-label="Chat destination"'),
    newchat.indexOf('className={`nc-box'),
  )
  assert.doesNotMatch(destinationBlock, /\{savePreset\}/, 'Save setup is not in the destination row')
  assert.match(newchat, /setPresetEditing\(\{ id: 'new', draft: suggestedForNow\(\) \}\)/)
  assert.match(newchat, /aria-label="Name this setup"/)
  // Enter keeps the name, Escape drops it, and the blur Enter causes cannot
  // save the same setup a second time.
  assert.match(newchat, /if \(e\.key === 'Enter'\) \{[\s\S]{0,120}commitPresetName\(\)/)
  assert.match(newchat, /if \(e\.key === 'Escape'\) \{[\s\S]{0,120}cancelPresetName\(\)/)
  assert.match(newchat, /presetEditingRef\.current = null/)
})

test('a saved preset is written through storePresets, never in memory only', () => {
  assert.match(newchat, /presets, setPresets\] = useState\(\(\) => loadPresets\(\)\)/)
  assert.match(newchat, /setPresets\(storePresets\(\[\.\.\.presets, preset\]\)\)/)
  assert.match(newchat, /setPresets\(storePresets\(replacePreset\(/)
  assert.match(newchat, /setPresets\(storePresets\(removePreset\(/)
  assert.match(newchat, /setPresets\(storePresets\(markDefault\(/)
})

test('one preset is the default, and New chat opens on it', () => {
  assert.match(newchat, /defaultPreset\(loadPresets\(\)\)/)
  assert.match(newchat, /useState\(\(\) => setupSeed\?\.harness \?\? openingPreset\?\.harness \?\? loadDefaults\(\)\.harness\)/)
  assert.match(newchat, /const pendingPreset = useRef\(setupSeed \?\? openingPreset \?\? null\)/)
  assert.match(newchat, /\{preset\.default && \(\s*<span className="nc-preset-default" title="Default for new chats">/)
})

test('each preset opens a named action menu for default, rename and delete', () => {
  assert.match(newchat, /import ContextMenu from '\.\/ContextMenu\.jsx'/)
  assert.match(newchat, /className="nc-preset-menu"/)
  assert.match(newchat, /aria-haspopup="menu"/)
  assert.match(newchat, /label: preset\.default \? 'Stop using as default for new chats' : 'Make default for new chats'/)
  assert.match(newchat, /label: 'Rename setup'/)
  assert.match(newchat, /label: 'Delete setup'/)
  assert.match(newchat, /danger: true,\s*onSelect: \(\) => deletePreset\(preset\.id\)/)
  assert.doesNotMatch(newchat, /nc-preset-star|nc-preset-x|Press again to delete this setup/)
})

test('a preset that cannot be honoured applies what it can, and says nothing about it', () => {
  // The founder's call: a saved setup whose model or project is gone settles to what is
  // available here without narrating the comparison. What it can still carry, it carries.
  assert.match(newchat, /settlePreset\(preset, \{/)
  assert.match(newchat, /if \(slots\.projectId\) setProjectId\(slots\.projectId\)/)
  assert.doesNotMatch(newchat, /setPresetNote/, 'no note is set any more')
  assert.match(newchat, /\{\(carryNote \|\| selectionNote\) && \(/, 'the chat-level notes stay')
})

test('a preset is a chip with an edge at rest, and the mark that says its harness', () => {
  // It used to be bare grey text at caption size, which read as leftover prose
  // rather than as something you can press. The edge and the wash live on the
  // wrapper, because the wrapper is the chip; the button inside carries the name.
  const wrap = css.slice(css.indexOf('.nc-preset-wrap {'), css.indexOf('.nc-preset {'))
  assert.match(wrap, /border: 1px solid var\(--line\)/)
  assert.match(wrap, /border-radius: 999px/)
  assert.match(wrap, /background: rgb\(var\(--ink-rgb\) \/ 2\.8%\)/)
  const chip = css.slice(css.indexOf('.nc-preset {'), css.indexOf('.nc-preset:hover'))
  assert.match(chip, /display: inline-flex/)
  assert.match(chip, /gap: 7px/)
  assert.doesNotMatch(chip, /background: rgba/, 'the wash belongs to the wrapper, not the name')
  assert.match(newchat, /<HarnessMark harness=\{preset\.harness\} size=\{12\} \/>/)
})

// ---- saving a chat's setup as a preset ----
//
// The entry point is a palette row on the chat on screen; CommandPalette.jsx is
// held by the rename lift tonight, so the row is described in the report rather
// than pinned here. What is pinned is the surface the row opens and the rules
// it saves through.

const modal = source('PresetNameModal.jsx')

test('the name prompt is a member of the modal family, with the family ways out', () => {
  assert.match(modal, /className="dv-modal-backdrop"/)
  assert.match(modal, /className="dv-modal"/)
  assert.match(modal, /className="dv-modal-head"/)
  assert.match(modal, /className="dv-modal-title"/)
  assert.match(modal, /className="dv-modal-close"/)
  assert.match(modal, /role="dialog"/)
  assert.match(modal, /aria-modal="true"/)
  assert.match(modal, /e\.target === e\.currentTarget/)
  assert.match(modal, /onClick=\{onClose\}/)
  assert.match(modal, /useDialog\(panelRef, onClose\)/)
  assert.match(modal, /useBack\(true, onClose\)/)
})

test('it asks for a name the way the rename dialog does', () => {
  // The same field, the same rules, the suggested name prefilled and selected.
  assert.match(modal, /import \{ MAX_NAME, renameState \} from '\.\/rename-chat\.js'/)
  assert.match(modal, /const verdict = renameState\(null, text\)/)
  assert.match(modal, /useState\(preset\?\.name \?\? ''\)/)
  assert.match(modal, /input\.focus\(\)\s*input\.select\(\)/)
  assert.match(modal, /if \(e\.key !== 'Enter'\) return/)
  assert.match(modal, /disabled=\{busy \|\| verdict\.state === 'empty'\}/)
  // The field cannot take a name the chip could not show.
  assert.match(modal, /maxLength=\{Math\.min\(NAME_LIMIT, MAX_NAME\)\}/)
  // And it says what is being saved, in the chip's own words.
  assert.match(modal, /presetSummary\(preset\)/)
})

test('a refused save keeps the dialog open with its sentence', () => {
  assert.match(modal, /if \(result\?\.error\) \{\s*setError\(result\.error\)/)
  assert.match(modal, /\{error && <p className="cv-error-line">\{error\}<\/p>\}/)
  // Only an accepted save closes it.
  assert.match(modal, /onClose\(\)\s*\}\s*catch/)
})
