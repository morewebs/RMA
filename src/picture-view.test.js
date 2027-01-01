import assert from 'node:assert/strict'
import test from 'node:test'

import { fitPicture, MAX_ZOOM, movePicture, pictureName, pinchPicture } from './picture-view.js'

test('a picture fits its viewport in either orientation without enlarging small originals', () => {
  assert.equal(fitPicture(80, 120, 800, 600).zoom, 1)
  assert.equal(fitPicture(1600, 800, 800, 400).zoom, 0.5)
  assert.equal(fitPicture(1600, 800, 800, 400, 1).zoom, 0.25)
  assert.equal(fitPicture(1600, 800, 800, 400, 2).zoom, 0.5)
  assert.equal(fitPicture(0, 0, 800, 400), null)
})

test('wheel zoom holds the picture point under the cursor, even after a pan', () => {
  const fit = fitPicture(1600, 800, 800, 400)
  const cursor = { x: 240, y: -120 }
  const zoomed = movePicture(fit, 1, cursor)
  const pan = movePicture(zoomed, 1, cursor, { x: 280, y: -90 })
  const closer = movePicture(pan, 2, cursor)
  for (const axis of ['x', 'y']) {
    assert.equal((cursor[axis] - zoomed[axis]) / zoomed.zoom, cursor[axis] / fit.zoom)
    assert.equal((cursor[axis] - closer[axis]) / closer.zoom, (cursor[axis] - pan[axis]) / pan.zoom)
  }
})

test('a drag cannot lose the picture, and zooming all the way out recentres it', () => {
  const fit = fitPicture(800, 400, 400, 200)
  const zoomed = movePicture(fit, 1)
  const drag = movePicture(zoomed, 1, { x: 0, y: 0 }, { x: 5000, y: -5000 })
  assert.equal(drag.x, 200)
  assert.equal(drag.y, -100)
  assert.equal(movePicture(drag, 100).zoom, MAX_ZOOM)
  assert.deepEqual(movePicture(drag, 0), fit)
})

test('a pinch follows the midpoint and leaves the stationary finger on the same pixel', () => {
  const fit = fitPicture(1200, 800, 600, 400)
  const pinch = pinchPicture(fit, { x: -50, y: 20 }, { x: 50, y: 20 }, { x: 150, y: 20 })
  assert.equal(pinch.zoom, 1)
  assert.equal(pinch.x, 50)
  assert.equal(pinch.y, -20)
})

test('downloads take a raster suffix from the original bytes, not a chat filename', () => {
  assert.equal(pictureName('screens/home.png', 'image/png'), 'home.png')
  assert.equal(pictureName('../work.exe', 'image/jpeg'), 'work.jpg')
  assert.equal(pictureName(undefined, 'image/webp'), 'Picture.webp')
  assert.equal(pictureName('page.png', 'text/html'), null)
  assert.equal(pictureName('drawing.svg', 'image/svg+xml'), null)
})
