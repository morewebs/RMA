// A view that opens over the app, with a bindable action and no default key.
export default {
  id: 'sample-popup',
  label: 'Sample window',
  icon: 'AppWindow',
  terms: [],
  group: null,
  tile: false,
  shortcut: { keys: null },
  mobileScoped: false,
  web: false,
  paired: false,
  directHidden: false,
  popup: true,
  smoke: { match: "(x.textContent || '').trim() === 'Sample window'" },
}
