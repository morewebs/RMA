// The terminal's colours. Its ground and its words are the app's own.

const DARK = {
  black: '#2a2a2c', red: '#ff8585', green: '#7fd6a4', yellow: '#e6c27a', blue: '#8ebfff', magenta: '#c4a7f5', cyan: '#7fd3cf', white: '#d6d6d6',
  brightBlack: '#8a8a90', brightRed: '#ffa3a3', brightGreen: '#a0e6bd', brightYellow: '#f3d899', brightBlue: '#b0d2ff', brightMagenta: '#d8c4fb', brightCyan: '#a4e4e0', brightWhite: '#ffffff',
}
const LIGHT = {
  black: '#24262a', red: '#b3283a', green: '#1c6f47', yellow: '#8a5a00', blue: '#1f62b8', magenta: '#7a3fc4', cyan: '#14736e', white: '#6a6d73',
  brightBlack: '#5c5f66', brightRed: '#c93a4c', brightGreen: '#24825a', brightYellow: '#9c6a0c', brightBlue: '#2f74cc', brightMagenta: '#8c54d4', brightCyan: '#1f857f', brightWhite: '#3a3d42',
}

/** `read(name)` gives the colour of one of the app's tokens. */
export function coloursOf(light, read) {
  const ground = read('--bg-app')
  const words = read('--text-1')
  const mark = light ? '#266ecc3d' : '#8ebfff47'
  const bar = light ? ['#0000002e', '#00000047', '#0000005c'] : ['#ffffff29', '#ffffff40', '#ffffff57']
  return {
    ...(light ? LIGHT : DARK),
    background: ground, foreground: words, cursor: words, cursorAccent: ground,
    selectionBackground: mark, selectionInactiveBackground: mark,
    overviewRulerBorder: ground,
    scrollbarSliderBackground: bar[0], scrollbarSliderHoverBackground: bar[1], scrollbarSliderActiveBackground: bar[2],
  }
}
