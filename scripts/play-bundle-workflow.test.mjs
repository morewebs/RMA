import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'

const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8')
const play = read('../.github/workflows/play.yml')
const release = read('../.github/workflows/release.yml')

test('the Play bundle is signed with the upload key and nothing else', () => {
  const build = play.slice(play.indexOf('\n  build:'), play.indexOf('\n  publish:'))
  assert.match(build, /VITE_ANDROID_DISTRIBUTION: play/)
  assert.match(build, /secrets\.ANDROID_PLAY_UPLOAD_KEYSTORE_BASE64/)
  assert.match(build, /secrets\.ANDROID_PLAY_UPLOAD_KEYSTORE_PASSWORD/)
  assert.match(build, /secrets\.ANDROID_PLAY_UPLOAD_KEYSTORE_ALIAS/)
  assert.doesNotMatch(build, /secrets\.ANDROID_KEYSTORE_/)
  assert.match(build, /storeFile=openremote-play-upload\.keystore\.p12/)
  assert.match(build, /tauri android build --aab/)
  assert.match(build, /jar verified\./)
  assert.match(build, /"\$sha256" != "\$UPLOAD_CERT_SHA256"/)
  assert.doesNotMatch(build, /access_token/)
})

test('GitHub releases carry no Play bundle', () => {
  assert.doesNotMatch(release, /\.aab|--aab|ANDROID_PLAY_/)
})

test('Gradle separates Play signing properties from the sideload key', () => {
  const gradle = read('../src-tauri/gen/android/app/build.gradle.kts')
  const ignored = read('../src-tauri/gen/android/.gitignore')
  assert.match(gradle, /if \(isPlay\) "play-keystore\.properties" else "keystore\.properties"/)
  assert.match(gradle, /!isPlay \|\| !isNightly/)
  assert.ok(ignored.split(/\r?\n/).includes('play-keystore.properties'))
})
