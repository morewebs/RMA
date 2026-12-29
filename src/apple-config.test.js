// The iPhone app's configuration, checked against what it has to agree
// with: the Android app's build number and sign-in scheme, the daemon's
// return address, and App Store Connect's rules for the icon.
import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
import test from 'node:test'

const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8')
const json = (path) => JSON.parse(read(path))

const base = json('../src-tauri/tauri.conf.json')
const ios = json('../src-tauri/tauri.ios.conf.json')
const android = json('../src-tauri/tauri.android.conf.json')

test('the iPhone build number moves with the Android versionCode', () => {
  // Both stores refuse an upload whose build number is not higher than the
  // last one. One number, bumped in one place, keeps both moving.
  assert.equal(ios.bundle.iOS.bundleVersion, String(base.bundle.android.versionCode),
    'set bundle.iOS.bundleVersion in tauri.ios.conf.json to bundle.android.versionCode')
})

test('the iPhone app ships no sidecar: the daemon runs in the app', () => {
  assert.deepEqual(ios.bundle.externalBin, [])
})

test('the iPhone app hears the same sign-in return address as Android', () => {
  const scheme = (conf) => conf.plugins['deep-link'].mobile[0].scheme
  assert.deepEqual(scheme(ios), scheme(android))
  const [name] = scheme(ios)
  // The daemon sends the sign-in back to this scheme ...
  const config = read('../daemon/crates/openremote-cloud/src/config.rs')
  assert.match(config, new RegExp(`APP_REDIRECT: &str = "${name.replaceAll('.', '\\.')}:/`))
  // ... and the merged Info.plist declares it, whatever the plugin does.
  assert.match(read('../src-tauri/Info.ios.plist'), new RegExp(`<string>${name.replaceAll('.', '\\.')}</string>`))
})

test('iPhone Cloud sign-in uses AuthenticationServices, not the generic browser opener', () => {
  assert.ok(ios.bundle.iOS.frameworks.includes('AuthenticationServices'))
  const shell = read('../src-tauri/src/mobile.rs')
  assert.match(shell, /#\[cfg\(target_os = "ios"\)\]\s*return ios::start_sign_in\(&app, url\)\.await/)
  const session = read('../src-tauri/apple/WebAuthentication.m')
  assert.match(session, /\[\[ASWebAuthenticationSession alloc\]\s+initWithURL:/)
  assert.match(session, /callbackURLScheme:scheme/)
  assert.match(session, /returned\(callbackURL\.absoluteString\.UTF8String\)/)
})

test('a site of a machine opens over the iPhone app, which has to go on carrying it', () => {
  assert.ok(ios.bundle.iOS.frameworks.includes('SafariServices'))
  assert.match(read('../src-tauri/src/mobile.rs'), /#\[cfg\(target_os = "ios"\)\]\s*if is_here\(&url\) \{\s*return ios::show_page\(&app, url\)\.await/)
  assert.match(read('../src-tauri/build.rs'), /\.file\("apple\/SafariPage\.m"\)/)
  assert.match(read('../src-tauri/apple/SafariPage.m'), /\[\[SFSafariViewController alloc\] initWithURL:url\]/)
})

test('the iPhone sign-in sheet uses the remaining monotonic deadline without timer leeway', () => {
  const session = read('../src-tauri/apple/WebAuthentication.m')
  assert.match(session, /dispatch_time\(DISPATCH_TIME_NOW,\s*\(int64_t\)\(remainingSeconds \* NSEC_PER_SEC\)\)/)
  assert.match(session, /dispatch_source_set_timer\(\w+, deadline, DISPATCH_TIME_FOREVER, 0\)/)
  assert.match(session, /activeContext == weakContext/)
  assert.match(session, /dispatch_source_cancel\(context\.timer\)/)
})

test('the system delivers external URLs through the single iPhone scene', () => {
  const plist = read('../src-tauri/Info.ios.plist')
  assert.match(plist, /<key>UIApplicationSceneManifest<\/key>\s*<dict>\s*<key>UIApplicationSupportsMultipleScenes<\/key>\s*<false\/>/)
  assert.match(plist, /<key>UISceneDelegateClassName<\/key>\s*<string>TaoSceneDelegate<\/string>/)
  assert.match(read('../src-tauri/src/mobile.rs'), /RunEvent::Opened \{ ref urls, \.\. \} = event[\s\S]*?sign_in_returned\(url\.to_string\(\)\)/)
})

test('no config the iPhone build loads carries the dev identifier', () => {
  const dev = json('../src-tauri/tauri.dev.conf.json')
  assert.notEqual(ios.identifier, dev.identifier)
})

test('every iPhone icon is opaque RGB: App Store Connect refuses an alpha channel', () => {
  const dir = new URL('../src-tauri/icons/ios/', import.meta.url)
  const names = readdirSync(dir).filter((name) => name.endsWith('.png'))
  assert.ok(names.includes('AppIcon-512@2x.png'), 'the 1024 px App Store icon is there')
  for (const name of names) {
    const png = readFileSync(new URL(name, dir))
    assert.equal(png.toString('ascii', 12, 16), 'IHDR', name)
    // IHDR colour type: 2 is RGB; 4 and 6 carry alpha.
    assert.equal(png[25], 2, `${name} has colour type ${png[25]}, not RGB`)
  }
})

test('the privacy manifest declares no tracking', () => {
  const manifest = read('../src-tauri/apple/PrivacyInfo.xcprivacy')
  assert.match(manifest, /<key>NSPrivacyTracking<\/key>\s*<false\/>/)
  assert.match(manifest, /<key>NSPrivacyTrackingDomains<\/key>\s*<array\/>/)
})

test('the dark console gets light status bar text on every iPhone', () => {
  const plist = read('../src-tauri/Info.ios.plist')
  assert.match(plist, /<key>UIStatusBarStyle<\/key>\s*<string>UIStatusBarStyleLightContent<\/string>/)
  assert.match(plist, /<key>UIViewControllerBasedStatusBarAppearance<\/key>\s*<false\/>/)
  assert.match(read('./palette.css'), /color-scheme: dark;/)
})
