import { findFolded, normalizeSearch } from './i18n/search-text.js'

// Where the typed words sit in a name as it is written, to mark them.
export const matchRange = (name, query) => findFolded(name, normalizeSearch(query))

export function filterPickerItems(items, query) {
  const needle = normalizeSearch(query)
  if (!needle) return items
  // A row may not have a name yet. Callers can also supply searchable
  // context, such as a folder path that need not take space in the list.
  const matches = (value) => normalizeSearch(value).includes(needle)
  return items.filter(({ name, searchText }) => matches(name) || matches(searchText))
}
