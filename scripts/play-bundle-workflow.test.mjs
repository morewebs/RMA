import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'

const release = readFileSync(new URL('../.github/workflows/release.yml', import.meta.url), 'utf8')

test('a manual release build verifies a Play-only signed AAB and never publishes it', () => {
  const android = release.slice(release.indexOf('  android:'), release.indexOf('  macos:'))
  const playStep = android.slice(android.indexOf('- name: build and verify the Play bundle'))
  assert.match(playStep, /if: github\.event_name == 'workflow_dispatch'/)
  assert.match(playStep, /VITE_ANDROID_DISTRIBUTION: play/)
  assert.match(playStep, /secrets\.ANDROID_PLAY_UPLOAD_KEYSTORE_BASE64/)
  assert.match(playStep, /secrets\.ANDROID_PLAY_UPLOAD_KEYSTORE_PASSWORD/)
  assert.match(playStep, /secrets\.ANDROID_PLAY_UPLOAD_KEYSTORE_ALIAS/)
  assert.match(playStep, /storeFile=openremote-play-upload\.keystore\.p12/)
  assert.match(playStep, /"\$play_sha256" == "\$github_sha256"/)
  assert.doesNotMatch(playStep, /secrets\.ANDROID_KEYSTORE_/)
  assert.match(playStep, /tauri android build --aab/)
  assert.match(playStep, /jarsigner -verify/)
  assert.match(playStep, /jar verified\./)
  assert.match(playStep, /name: android-play-bundle/)
  const publisher = release.slice(release.indexOf('  publish:'))
  assert.match(publisher, /if: github\.event_name != 'workflow_dispatch'/)
  assert.doesNotMatch(publisher, /android-play-bundle|\.aab/)
})

test('Gradle separates Play signing properties from the sideload key', () => {
  const gradle = readFileSync(new URL('../src-tauri/gen/android/app/build.gradle.kts', import.meta.url), 'utf8')
  const ignored = readFileSync(new URL('../src-tauri/gen/android/.gitignore', import.meta.url), 'utf8')
  assert.match(gradle, /if \(isPlay\) "play-keystore\.properties" else "keystore\.properties"/)
  assert.match(gradle, /!isPlay \|\| !isNightly/)
  assert.ok(ignored.split(/\r?\n/).includes('play-keystore.properties'))
})
