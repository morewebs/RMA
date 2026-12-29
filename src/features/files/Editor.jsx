// The text editor: CodeMirror in the app's own colours. Loaded with the first
// file that is opened, never before.

import { useEffect, useImperativeHandle, useRef } from 'react'
import { closeBrackets, closeBracketsKeymap } from '@codemirror/autocomplete'
import { defaultKeymap, history, historyKeymap, indentLess, indentMore } from '@codemirror/commands'
import { HighlightStyle, bracketMatching, foldGutter, foldKeymap, indentOnInput, indentUnit, syntaxHighlighting } from '@codemirror/language'
import { unifiedMergeView } from '@codemirror/merge'
import { highlightSelectionMatches, search, searchKeymap } from '@codemirror/search'
import { Compartment, EditorState, StateEffect, StateField } from '@codemirror/state'
import { Decoration, EditorView, drawSelection, highlightActiveLine, highlightActiveLineGutter, highlightSpecialChars, keymap, lineNumbers } from '@codemirror/view'
import { tags as t } from '@lezer/highlight'
import { languageOf } from './languages.js'

const theme = EditorView.theme({
  '&': { height: '100%', color: 'var(--text-1)', backgroundColor: 'transparent', fontSize: 'var(--fm-code, 13px)' },
  '&.cm-focused': { outline: 'none' },
  '.cm-scroller': { fontFamily: 'var(--font-mono)', lineHeight: '1.55', overscrollBehavior: 'contain' },
  '.cm-content': { padding: '8px 0 40vh', caretColor: 'var(--text-1)' },
  '.cm-line': { padding: '0 16px 0 8px' },
  '.cm-gutters': { backgroundColor: 'var(--bg-app)', color: 'var(--text-3)', border: '0' },
  '.cm-lineNumbers .cm-gutterElement': { padding: '0 4px 0 12px', minWidth: '36px' },
  '.cm-foldGutter .cm-gutterElement': { padding: '0 4px', opacity: '0' },
  '.cm-gutters:hover .cm-foldGutter .cm-gutterElement': { opacity: '1' },
  '.cm-activeLine, .cm-activeLineGutter': { backgroundColor: 'transparent' },
  '&.cm-focused .cm-activeLineGutter': { color: 'var(--text-1)' },
  '.cm-cursor': { borderLeftColor: 'var(--text-1)' },
  '.cm-selectionBackground, &.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground': { backgroundColor: 'var(--fm-selection)' },
  '.cm-selectionMatch': { backgroundColor: 'var(--surface-hover)' },
  '&.cm-focused .cm-matchingBracket': { backgroundColor: 'var(--surface-pressed)', outline: 'none' },
  '.cm-found-line': { backgroundColor: 'rgb(242 186 101 / 18%)' },
  '.cm-foldPlaceholder': { border: '0', background: 'none', color: 'var(--text-3)' },
  '.cm-searchMatch': { backgroundColor: 'rgb(242 186 101 / 28%)' },
  '.cm-searchMatch-selected': { backgroundColor: 'rgb(242 186 101 / 55%)' },
  '.cm-panels': { backgroundColor: 'var(--bg-app)', color: 'var(--text-2)', border: '0' },
  '.cm-panels-top': { borderBottom: '1px solid var(--line)' },
  '.cm-panel.cm-search': { display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: '6px', padding: '8px 36px 8px 12px', font: '400 13px/18px var(--font-sans)' },
  '.cm-panel.cm-search br': { display: 'none' },
  '.cm-panel.cm-search label': { display: 'inline-flex', alignItems: 'center', gap: '4px', fontSize: '12px' },
  '.cm-panel.cm-search .cm-textfield': { height: '28px', margin: '0', padding: '0 8px', border: '0', borderRadius: '6px', backgroundColor: 'var(--surface-field)', color: 'var(--text-1)', fontSize: '13px' },
  '.cm-panel.cm-search .cm-button': { height: '28px', margin: '0', padding: '0 8px', border: '0', borderRadius: '6px', background: 'none', color: 'var(--text-2)', fontSize: '13px' },
  '.cm-panel.cm-search .cm-button:hover': { backgroundColor: 'var(--surface-hover)', color: 'var(--text-1)' },
  '.cm-panel.cm-search [name=close]': { top: '10px', right: '12px', width: '24px', height: '24px', color: 'var(--text-3)', fontSize: '16px' },
  '.cm-deletedChunk': { backgroundColor: 'rgb(255 133 133 / 12%)', paddingLeft: '8px' },
  '&.cm-merge-b .cm-changedLine, .cm-inlineChangedLine': { backgroundColor: 'rgb(101 207 156 / 12%)' },
  '&.cm-merge-b .cm-changedText': { background: 'rgb(101 207 156 / 24%)' },
  '.cm-deletedChunk .cm-deletedText': { background: 'rgb(255 133 133 / 24%)' },
  '.cm-changeGutter': { width: '3px', paddingLeft: '0' },
})

const colours = syntaxHighlighting(HighlightStyle.define([
  { tag: [t.comment, t.meta], color: 'var(--text-3)' },
  { tag: [t.keyword, t.operatorKeyword, t.modifier, t.controlKeyword, t.definitionKeyword, t.moduleKeyword], color: 'var(--fm-keyword)' },
  { tag: [t.string, t.special(t.string), t.regexp, t.character, t.inserted], color: 'var(--fm-string)' },
  { tag: [t.number, t.bool, t.null, t.atom, t.unit], color: 'var(--fm-number)' },
  { tag: [t.function(t.variableName), t.function(t.propertyName), t.labelName, t.macroName], color: 'var(--fm-call)' },
  { tag: [t.typeName, t.className, t.namespace, t.tagName], color: 'var(--fm-type)' },
  { tag: [t.propertyName, t.attributeName, t.definition(t.propertyName)], color: 'var(--fm-property)' },
  { tag: [t.operator, t.punctuation, t.bracket, t.separator], color: 'var(--text-2)' },
  { tag: [t.heading, t.strong], fontWeight: '600' },
  { tag: t.emphasis, fontStyle: 'italic' },
  { tag: [t.link, t.url], color: 'var(--text-accent)' },
  { tag: [t.deleted, t.invalid], color: 'var(--red)' },
]))

// The line somebody came here for stays marked until they do something.
const markLine = StateEffect.define()
const found = StateField.define({
  create: () => Decoration.none,
  update(marks, change) {
    for (const effect of change.effects) if (effect.is(markLine)) return effect.value === null ? Decoration.none : Decoration.set([Decoration.line({ class: 'cm-found-line' }).range(effect.value)])
    return change.docChanged ? Decoration.none : marks
  },
  provide: (field) => EditorView.decorations.from(field),
})
const unmark = (editor) => { if (editor.state.field(found).size) editor.dispatch({ effects: markLine.of(null) }); return false }

/** As the file does it: tabs, or as many spaces as its first indented line. */
function indentOf(text) {
  const found = text.slice(0, 20_000).match(/^(\t| {2,8})(?=\S)/m)?.[1]
  return found === '\t' ? '\t' : ' '.repeat(Math.min(found?.length ?? 2, 8))
}

/**
 * `value` is taken once, and again whenever `round` moves. `against` shows the
 * changes from another text. `line` is brought into sight.
 */
export default function Editor({ handle, name, value, round = 0, readOnly = false, against = null, line = null, wrap = false, label, onChange, onSave, onSelect, onLeave }) {
  const box = useRef(null)
  const view = useRef(null)
  const said = useRef({})
  said.current = { onChange, onSave, onSelect, onLeave }
  const parts = useRef(null)
  // Tab walks through the page until somebody works in the text, then it indents.
  const working = useRef(false)
  parts.current ??= { language: new Compartment(), write: new Compartment(), wrap: new Compartment(), merge: new Compartment() }

  useEffect(() => {
    const { language, write, wrap: wraps, merge } = parts.current
    const editor = new EditorView({
      parent: box.current,
      state: EditorState.create({
        doc: value,
        extensions: [
          lineNumbers(), foldGutter(), highlightSpecialChars(), history(), drawSelection(), indentOnInput(), bracketMatching(), closeBrackets(),
          highlightActiveLine(), highlightActiveLineGutter(), highlightSelectionMatches(), search({ top: true }),
          indentUnit.of(indentOf(value)), theme, colours,
          keymap.of([
            { key: 'Mod-s', preventDefault: true, run: () => { said.current.onSave?.(); return true } },
            ...closeBracketsKeymap, ...defaultKeymap, ...searchKeymap, ...historyKeymap, ...foldKeymap,
            { key: 'Tab', run: (view) => working.current && indentMore(view), shift: (view) => working.current && indentLess(view) },
            { key: 'Escape', run: () => { said.current.onLeave?.(); return true } },
          ]),
          EditorView.contentAttributes.of({ 'aria-label': label, 'aria-description': 'Escape leaves the text.', class: 'pv' }),
          EditorView.domEventHandlers({
            mousedown: (event, view) => { working.current = true; return unmark(view) },
            keydown: (event, view) => unmark(view),
            blur: () => { working.current = false },
          }),
          found,
          write.of([]), wraps.of([]), language.of([]), merge.of([]),
          EditorView.updateListener.of((update) => {
            if (update.docChanged && !update.transactions.some((each) => each.isUserEvent('rma'))) said.current.onChange?.(update.state.doc.toString())
            if (update.view.hasFocus && (update.docChanged || !update.state.selection.main.empty)) working.current = true
            if (update.selectionSet || update.docChanged) {
              const { from, to, empty } = update.state.selection.main
              said.current.onSelect?.(empty ? null : {
                from: update.state.doc.lineAt(from).number, to: update.state.doc.lineAt(to).number, text: update.state.sliceDoc(from, to),
              })
            }
          }),
        ],
      }),
    })
    view.current = editor
    return () => { view.current = null; editor.destroy() }
    // The text is replaced below, and the rest is set through compartments.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  // Another text for the same file: only what differs moves, so the place holds.
  useEffect(() => {
    const editor = view.current
    const now = editor.state.doc.toString()
    const next = value.replace(/\r\n?/g, '\n')
    if (now === next) return
    let start = 0
    const shortest = Math.min(now.length, next.length)
    while (start < shortest && now[start] === next[start]) start += 1
    let end = 0
    while (end < shortest - start && now[now.length - 1 - end] === next[next.length - 1 - end]) end += 1
    editor.dispatch({ changes: { from: start, to: now.length - end, insert: next.slice(start, next.length - end) }, userEvent: 'rma' })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [round])

  useEffect(() => {
    view.current.dispatch({ effects: parts.current.write.reconfigure([EditorState.readOnly.of(readOnly), EditorView.editable.of(!readOnly)]) })
  }, [readOnly])
  useEffect(() => {
    view.current.dispatch({ effects: parts.current.wrap.reconfigure(wrap ? EditorView.lineWrapping : []) })
  }, [wrap])
  useEffect(() => {
    view.current.dispatch({ effects: parts.current.merge.reconfigure(against === null ? [] : unifiedMergeView({ original: against, mergeControls: false, highlightChanges: true, gutter: true })) })
  }, [against])
  useEffect(() => {
    let left = false
    languageOf(name).then((support) => {
      if (!left && support) view.current?.dispatch({ effects: parts.current.language.reconfigure(support) })
    }, () => {})
    return () => { left = true }
  }, [name])
  useEffect(() => {
    if (!line) return
    const editor = view.current
    const at = editor.state.doc.line(Math.min(Math.max(line, 1), editor.state.doc.lines))
    editor.dispatch({ selection: { anchor: at.from }, effects: [EditorView.scrollIntoView(at.from, { y: 'center' }), markLine.of(at.from)] })
  }, [line])
  useImperativeHandle(handle, () => ({ focus: () => { view.current?.focus(); working.current = true }, text: () => view.current?.state.doc.toString() ?? null }), [])

  return <div className="fm-editor" ref={box} dir="ltr" />
}
