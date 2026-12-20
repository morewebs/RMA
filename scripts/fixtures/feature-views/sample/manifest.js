// A routed view that uses every optional list: a sidebar group and tile, a
// default key, web and paired consoles, Direct mode and a phone's Machine.
export default {
  id: 'sample',
  label: 'Sample',
  icon: 'Cube',
  terms: ['fixture', 'example'],
  group: 'Work',
  tile: true,
  shortcut: { keys: 'Mod+Alt+Shift+Y' },
  mobileScoped: 'allow-local',
  web: true,
  paired: true,
  directHidden: true,
  popup: false,
  smoke: { palette: true },
}
