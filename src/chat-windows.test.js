import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import {
  canPopOutChat,
  isPopoutChatWindow,
  parsePopoutQuery,
  popoutWindowTitle,
} from './chat-windows.js'
import { chatRights } from './chat-header.js'
import { chatMenu } from './chat-menu.js'

const read = (rel) => readFileSync(new URL(rel, import.meta.url), 'utf8')

test('parsePopoutQuery extracts a valid standalone chat target and rejects incomplete queries', () => {
  assert.deepEqual(parsePopoutQuery('?window=chat&chatId=chat-123'), { chatId: 'chat-123' })
  assert.deepEqual(parsePopoutQuery('?window=chat&chatId=abc%2Fdef%201'), { chatId: 'abc/def 1' })
  assert.equal(parsePopoutQuery(''), null)
  assert.equal(parsePopoutQuery('?window=chat'), null)
  assert.equal(parsePopoutQuery('?window=chat&chatId=%20%20'), null)
  assert.equal(parsePopoutQuery('?window=main&chatId=chat-123'), null)
  assert.equal(isPopoutChatWindow('?window=chat&chatId=chat-123'), true)
  assert.equal(isPopoutChatWindow('?mobile=1'), false)
})

test('canPopOutChat is enabled only in the desktop Tauri shell', () => {
  assert.equal(canPopOutChat({ tauri: true, mobile: false, web: false, paired: false }), true)
  assert.equal(canPopOutChat({ tauri: false, mobile: false, web: false, paired: false }), false)
  assert.equal(canPopOutChat({ tauri: true, mobile: true, web: false, paired: false }), false)
  assert.equal(canPopOutChat({ tauri: true, mobile: false, web: true, paired: false }), false)
  assert.equal(canPopOutChat({ tauri: true, mobile: false, web: false, paired: true }), false)
})

test('popoutWindowTitle strips control whitespace and falls back cleanly', () => {
  assert.equal(popoutWindowTitle('  Germany\nlatency\tcheck  '), 'Germany latency check')
  assert.equal(popoutWindowTitle('   '), 'New chat')
  assert.equal(popoutWindowTitle(null), 'New chat')
})

test('ChatHeader menu exposes Open in new window only when popout right is granted', () => {
  const withPopout = chatRights({ status: 'idle' }, { access: 'here', canRename: true, canPopOut: true })
  assert.equal(withPopout.popout, true)
  assert.equal(chatMenu({ popout: withPopout.popout && {}, rename: {} })[0].label, 'Open in new window')

  const withoutPopout = chatRights({ status: 'idle' }, { access: 'here', canRename: true })
  assert.equal(withoutPopout.popout, false)
  assert.equal(chatMenu({ popout: withoutPopout.popout && {}, rename: {} })[0].id, 'rename')
})

test('pop-out shell commands are declared, registered, and tightly scoped to trusted webviews', () => {
  const build = read('../src-tauri/build.rs')
  const desktop = read('../src-tauri/src/desktop.rs')
  const mainCap = JSON.parse(read('../src-tauri/capabilities/default.json'))
  const popoutCap = JSON.parse(read('../src-tauri/capabilities/chat-window.json'))

  const commands = [
    'chat_window_open',
    'chat_window_set_pin',
    'chat_window_state',
    'chat_window_update',
    'chat_window_dock',
    'chat_window_show_main',
    'chat_window_forward_action',
  ]
  for (const cmd of commands) {
    assert.ok(build.includes(`"${cmd}"`), `${cmd} is declared in build.rs`)
    assert.ok(desktop.includes(`chat_windows::${cmd}`), `${cmd} is registered in desktop.rs`)
  }

  assert.deepEqual(popoutCap.webviews, ['chat-win-*'])
  assert.equal('windows' in popoutCap, false, 'pop-out capability must never scope by window')
  assert.ok(mainCap.permissions.includes('allow-chat-window-open'))
  assert.ok(mainCap.permissions.includes('allow-chat-window-state'))
  assert.ok(popoutCap.permissions.includes('allow-chat-window-set-pin'))
  assert.ok(popoutCap.permissions.includes('allow-chat-window-dock'))
  assert.ok(popoutCap.permissions.includes('allow-chat-window-show-main'))
  assert.ok(popoutCap.permissions.includes('allow-daemon-info'))
  assert.equal(
    popoutCap.permissions.some((p) => p === 'allow-browser-cdp' || p === 'allow-browser-open'),
    false,
    'pop-out windows do not hold built-in browser tab permissions',
  )
})

test('desktop shell broadcasts daemon status to pop-outs and keeps main alive while pop-outs exist', () => {
  const desktop = read('../src-tauri/src/desktop.rs')
  assert.match(desktop, /chat_windows::has_open_windows\(window\.app_handle\(\)\)/)
  assert.match(desktop, /chat_windows::on_window_destroyed\(window\.app_handle\(\), window\.label\(\)\)/)
  assert.match(desktop, /for label in chat_windows::all_labels\(app\)/)
})

test('pop-out creation uses async Tauri IPC to avoid a WebView2 deadlock on Windows', () => {
  const rust = read('../src-tauri/src/chat_windows.rs')
  assert.match(rust, /#\[tauri::command\]\s+pub async fn chat_window_open\(/)
})

test('pop-out shell wires pin on top, reopen in main window, desktop Enter handling, and reduced motion', () => {
  const shell = read('./ChatWindowShell.jsx')
  const app = read('./App.jsx')
  const main = read('./main.jsx')
  const css = read('./chat-window.css')

  assert.match(main, /if \(!overlay && !isPopoutChatWindow\(\)\) startUpdateChecks\(\)/)
  assert.match(app, /\{popout \? <ChatWindowShell initialChatId=\{popout\.chatId\} \/> : <Shell \/>\}/)
  assert.match(app, /listenFocusInMain\(/)
  assert.match(app, /listenForwardedAction\(/)
  assert.match(app, /onPopOut=\{desktopPopout \? popOutChat : null\}/)

  assert.match(shell, /aria-pressed=\{pinned\}/)
  assert.match(shell, /aria-label="Open in main window"/)
  assert.match(shell, /dockChatWindow\(activeChatId\)/)
  assert.match(shell, /showMainWindow\(\)/)
  assert.match(shell, /<PhoneLayoutContext\.Provider value=\{false\}>/)
  // Its bar holds the chat's own tools, Changes among them.
  assert.match(shell, /<div ref=\{setToolsSlot\} className="cw-team" \/>/)
  assert.match(shell, /toolsSlot=\{toolsSlot\}/)
  assert.match(shell, /if \(payload\?\.chatId === activeChatId\) closeWindow\(\)/)
  assert.match(shell, /<RenameChatModal/)
  assert.match(shell, /popoutHeader/)

  assert.match(css, /@media \(prefers-reduced-motion: reduce\)/)
  assert.match(css, /html\[data-reduce-motion\]/)
})
