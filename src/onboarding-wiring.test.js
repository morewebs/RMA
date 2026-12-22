// The first run's install offer, wired: the step exists only where the rule
// says it does, it opens the one installer the console already has and never
// installs anything itself, and the way past it is a plain button.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'

const source = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')

test('the offer is computed from the console, and the step shows only while it exists', () => {
  const view = source('Onboarding.jsx')
  assert.match(view, /import \{\n?[\s\S]{0,200}installOffer,/)
  assert.match(view, /const offer = installOffer\(capabilities\)/)
  assert.match(view, /const installed = installedHarnesses\(capabilities\)/)
  assert.match(view, /\{step === 'agents' && \(/)
  assert.match(view, /\{offer\.line\}/)
})

test('it opens the harness manager where the person is, and installs nothing itself', () => {
  const view = source('Onboarding.jsx')
  assert.match(view, /import HarnessManagerModal from '\.\/HarnessManagerModal\.jsx'/)
  assert.match(view, /\{managing && <HarnessManagerModal onClose=\{\(\) => setManaging\(false\)\} \/>\}/)
  assert.match(view, /onClick=\{\(\) => setManaging\(true\)\}/)
  // No second installer, no route: the wizard only opens the surface.
  assert.doesNotMatch(view, /installHarness/)
  assert.doesNotMatch(view, /api\./)
})

test('skipping is a button, not a wall: it lands on the ready screen', () => {
  const view = source('Onboarding.jsx')
  assert.match(view, />\s*Skip for now\s*</)
  assert.match(view, /onClick=\{\(\) => setStep\(afterAgents\)\}/)
  assert.match(view, /const afterAgents = startManual \? 'ready' : 'practice'/)
  assert.match(view, /Install an App/)
})

test('the step runs after the connection and before the ready screen', () => {
  const view = source('Onboarding.jsx')
  // The daemon's answer is what moves the wizard on, and it moves it to the
  // offer only when there is one.
  assert.match(view, /const afterSetup = \(\) => resume \?\? \(offer\.offer \? 'agents' : startManual \? 'ready' : 'practice'\)/)
  assert.match(view, /setStep\(afterSetup\(\)\)/)
  // The offer stands down by itself once an install lands.
  assert.match(view, /if \(step === 'agents' && offer\.known && !offer\.offer\) setStep\(afterAgents\)/)
  // The dots follow the steps the rule returns.
  assert.match(view, /const steps = onboardingSteps\(\{ manual, offer: offer\.offer, practice: !startManual \}\)/)
  assert.match(view, /const dotOn = stepIndex\(steps, step\)/)
})

test('the ready screen speaks from the rules, and the old screens still work', () => {
  const view = source('Onboarding.jsx')
  // The sentence comes from the rule, and the rule is told whether the daemon has
  // answered: an unanswered poll used to read as "no agent is installed".
  assert.match(view, /<p className="ob-sub">\{readyLine\(installed, \{ known: capabilities != null \}\)\}<\/p>/)
  assert.match(view, /harnessState\(h\)/)
  // An agent installed but not signed in does not wear the ready green.
  assert.match(view, /ob-harness--quiet/)
  // The welcome, the quiet beat and the manual form are untouched.
  assert.match(view, /One window for all your coding agents/)
  assert.match(view, /Getting RMA ready/)
  assert.match(view, /Connect by address/)
  assert.match(view, /onClick=\{onDismiss\}/)
})

test('the quiet row style exists for the states that are not ready', () => {
  const css = source('onboarding.css')
  assert.match(css, /\.ob-harness--quiet \{/)
  assert.match(css, /\.ob-harness--quiet \.ob-harness-state \{/)
})

test('the welcome is one column: mark, promise, apps, then one full width action', () => {
  const view = source('Onboarding.jsx')
  assert.match(view, /<SplashMark className="ob-mark" \/>/)
  assert.match(view, /<ul className="ob-apps" aria-label=/)
  assert.match(view, /className="ob-cta ob-cta--primary ob-start"/)
  assert.match(source('onboarding.css'), /\.ob-start \{/)
})

test('the first run neither asks for nor shows the person\'s name', () => {
  assert.doesNotMatch(source('Onboarding.jsx'), /NAME_KEY|call you|setName/)
  assert.doesNotMatch(source('onboarding-story.js'), /NAME_KEY|user-name|cleanName/)
})

test('the ready screen can step back to the page before it', () => {
  const view = source('Onboarding.jsx')
  // Back walks the dots' own list backwards from the ready screen, and the
  // quiet setup beat is not a target: it has no control and would only send
  // a connected console forward again.
  assert.match(view, /const backStep = /)
  assert.match(view, /steps\.indexOf\('ready'\) - 1/)
  assert.match(view, /steps\[i\] !== 'setup'/)
  assert.match(view, /onClick=\{\(\) => setStep\(backStep\)\}/)
  // The control sits at the top of the ready panel, above its title.
  const readyAt = view.indexOf("{step === 'ready' && (")
  const backAt = view.indexOf('className="ob-back"', readyAt)
  const titleAt = view.indexOf("You&apos;re all set")
  assert.ok(readyAt !== -1 && backAt > readyAt && titleAt > backAt)
  // The dots stay alone in the footer's centered column.
  const css = source('onboarding.css')
  assert.match(css, /\.ob-footer \{/)
  assert.match(css, /\.ob-back \{[^}]*align-self: flex-start/)
  assert.match(css, /\.ob-progress \{[^}]*grid-column: 2/)
})

test('the keyed stage and centered progress keep a usable motion-off path', () => {
  const view = source('Onboarding.jsx')
  assert.match(view, /className="ob-stage" data-step=\{step\} key=\{step\}/)
  assert.match(view, /role="progressbar" aria-label="Setup progress"/)
  assert.match(view, /aria-valuemax=\{steps.length\} aria-valuenow=\{dotOn \+ 1\}/)
  const css = source('onboarding.css')
  assert.match(css, /@media \(prefers-reduced-motion: no-preference\) \{\s*html:not\(\[data-reduce-motion\]\) \.ob-progress > span \{\s*transition: background-color/)
})

test('the access key is typed into a masked field', () => {
  const view = source('Onboarding.jsx')
  // One field's own tag, from its opening to its close.
  const field = (name) => view.match(new RegExp(`<input(?:(?!/>)[\\s\\S])*name="${name}"(?:(?!/>)[\\s\\S])*/>`))
  const key = field('daemon-key')
  assert.ok(key, 'the key field exists and has a name')
  assert.match(key[0], /type="password"/)
  // Not a sign-in: autofill is off, as on the console's other secret fields.
  assert.match(key[0], /autoComplete="off"/)
  assert.match(key[0], /spellCheck=\{false\}/)
  assert.match(key[0], /aria-label="Access key"/)
  // The address stays readable, and both fields are named.
  const address = field('daemon-address')
  assert.ok(address)
  assert.doesNotMatch(address[0], /type="password"/)
})

test('the setup beat offers the connect form early, in a slot that is always there', () => {
  const view = source('Onboarding.jsx')
  // Two timers: the offer, and the unchanged wait that opens the form by itself.
  assert.match(view, /setTimeout\(\(\) => setOffered\(true\), CONNECT_OFFER_MS\)/)
  assert.match(view, /setTimeout\(\(\) => setManual\(true\), SLOW_BOOT_MS\)/)
  assert.doesNotMatch(view, /setTimeout\([^)]*\), \d+\)/, 'no bare delay in the view')
  // The slot is drawn with the beat, offered or not, so nothing above it moves
  // when the link appears; until then the link cannot be reached.
  const beat = view.slice(view.indexOf("{step === 'setup' && !manual && ("), view.indexOf("{step === 'setup' && manual && ("))
  assert.match(beat, /className="ob-offer" data-offered=\{offered \|\| undefined\}/)
  assert.match(beat, /disabled=\{!offered\}/)
  assert.match(beat, /Connect by address instead/)
  // A phone has no service of its own to point at, as on the waiting screen.
  assert.match(beat, /\{!isMobile && \(/)
  // The form opened by choice can be left again, back to the beat.
  assert.match(view, /connectFormLine\(\{ chosen \}\)/)
  assert.match(view, /\{chosen && !onDismiss && \(\s*<button type="button" className="ob-cta" onClick=\{leaveForm\}>/)
})

test('the offer holds its place and eases in only when motion is allowed', () => {
  const css = source('onboarding.css')
  const slot = css.match(/\.ob-offer \{[^}]*\}/)
  assert.ok(slot)
  // Hidden but laid out: its room is reserved from the first frame.
  assert.match(slot[0], /visibility: hidden/)
  assert.match(slot[0], /opacity: 0/)
  assert.doesNotMatch(slot[0], /display: none/)
  assert.match(css, /\.ob-offer\[data-offered\] \{[^}]*visibility: visible[^}]*\}/)
  assert.match(css, /@media \(prefers-reduced-motion: no-preference\) \{[\s\S]*?html:not\(\[data-reduce-motion\]\) \.ob-offer \{\s*transition: opacity/)
})
