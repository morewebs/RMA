// Synchronous and dependency-free so the recovery shell uses the saved
// appearance even if the React bundle is slow or unavailable.
(() => {
  try {
    const appearance = JSON.parse(localStorage.getItem('openremote-prefs'))?.appearance
    const light = appearance === 'light' ||
      (appearance === 'system' && matchMedia('(prefers-color-scheme: light)').matches)
    if (!light) return
    document.documentElement.setAttribute('data-theme', 'light')
    document.querySelector('meta[name="theme-color"]')?.setAttribute('content', '#fbfcfe')
  } catch { /* Inaccessible preferences leave the default dark appearance. */ }
})()
