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

test('the saved setups stand under the headline, and only when there are any', () => {
  // They set the whole chat, so they are not in the box beside the pickers, and
  // someone without any sees no empty row.
  assert.match(newchat, /const presetsRow = presets\.length > 0 && !onlyStarred && \(/)
  const beneath = newchat.indexOf('className="nc-beneath"')
  const composer = newchat.indexOf('className="cv-composer"')
  assert.ok(beneath > 0 && composer > beneath, 'the headline comes before the message box')
  assert.match(newchat.slice(beneath, composer), /: presetsRow\}/)
  assert.doesNotMatch(newchat.slice(composer), /\{presetsRow\}/, 'the box does not hold the chips')
  // They come and go without moving the headline.
  assert.match(css, /\.nc-beneath \{\s*position: absolute;/)
  assert.match(css, /\.nc-presets \{[^}]*overflow-x: auto/, 'one line, which scrolls sideways')
  assert.doesNotMatch(css, /\.nc-presets \{[^}]*flex-wrap: wrap/)
  assert.match(newchat, /className="nc-presets-bar" role="group" aria-label="Saved setups"/)
  assert.match(newchat, /<button[\s\S]{0,120}className={`nc-preset/)
  // A mouse wheel only has a vertical delta; over the one-line row it moves the
  // chips sideways instead of scrolling the page.
  assert.match(newchat, /list\.addEventListener\('wheel', onWheel, \{ passive: false \}\)/)
  assert.match(newchat, /requestAnimationFrame\(tick\)/, 'the wheel scroll is eased with animation frames')
  assert.match(newchat, /prefers-reduced-motion: reduce[\s\S]{0,120}data-reduce-motion/, 'and reduced motion skips it')
  assert.match(newchat, /event\.preventDefault\(\)/)
})

test('the line on top of the box says where the chat runs, and More holds the rest', () => {
  const strip = newchat.slice(newchat.indexOf('className="nc-above"'), newchat.indexOf('className="cv-box nc-box"'))
  assert.match(strip, /data-picker="machine"/)
  assert.match(strip, /aria-label="More choices for this chat"/)
  // The folder stands beside the computer: where a chat runs is chosen in one place.
  assert.match(strip, /\{!mobileStatus && \(\s*<button[\s\S]*?data-picker="project"/)
  assert.match(strip, /aria-label=\{`\$\{place\}, change folder`\}/)
  // A name in another script keeps its own direction, and blurs in privacy mode.
  assert.match(strip, /<bdi key=\{place\} className=\{chosenProject \|\| unresolvedProject \? 'nc-context-label nc-place-name pv'/)
  assert.match(newchat, /: !unresolvedProject \? 'Home folder'/)
  const more = newchat.slice(newchat.indexOf('const moreItems = ['), newchat.indexOf('const notices = ('))
  for (const label of ['Start in a new worktree', 'App account', 'Save this setup', 'Saved setups']) assert.ok(more.includes(`label: '${label}'`), label)
})

test('the headline chooses nothing', () => {
  const headline = newchat.slice(newchat.indexOf('className="nc-welcome"'), newchat.indexOf('className="nc-beneath"'))
  assert.match(headline, /'New chat'\}<\/h1>/)
  assert.doesNotMatch(headline, /<button|data-picker/)
})

test('a lone starred setup has no row, and More can still let go of it', () => {
  assert.match(newchat, /const onlyStarred = presets\.length === 1 && presets\[0\]\.id === starred/)
  assert.match(newchat, /onlyStarred \? \[[\s\S]*?label: 'Remove star'[\s\S]*?label: 'Delete setup'/)
})

test('saving a setup names it in place, one step', () => {
  assert.match(newchat, /label: 'Save this setup',[\s\S]{0,140}onSelect: beginSave/)
  assert.match(newchat, /presetEditing\?\.id === 'new' \? presetNameInput\(presetEditing\)/)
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
})

test('one preset is starred, and New chat opens on it', () => {
  assert.match(newchat, /start: loadStart\(\), setups: loadPresets\(\)/)
  assert.match(newchat, /const isStarred = preset\.id === starred/)
  assert.match(newchat, /const pendingPreset = useRef\(opening\.pending\)/)
  assert.match(newchat, /\{isStarred && \(\s*<span className="nc-preset-default" title="New chats start with this">/)
})

test('each preset opens a named action menu for its star, rename and delete', () => {
  assert.match(newchat, /import ContextMenu from '\.\/ContextMenu\.jsx'/)
  assert.match(newchat, /className="nc-preset-menu"/)
  assert.match(newchat, /aria-haspopup="menu"/)
  assert.match(newchat, /label: isStarred \? 'Remove star' : 'Star, so new chats start with this'/)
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
  assert.match(newchat, /<BoxNotice open=\{Boolean\(carryNote \?\? selectionNote\)\}/, 'the chat-level notes stay')
})

test('a preset is a line of text with the mark that says its harness, and no box', () => {
  // Only the pointer fills it. The mark and the size say it can be pressed.
  const wrap = css.slice(css.indexOf('.nc-preset-wrap {'), css.indexOf('.nc-preset {'))
  const rest = wrap.slice(0, wrap.indexOf('}'))
  assert.doesNotMatch(rest, /border:|background: |box-shadow/)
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
