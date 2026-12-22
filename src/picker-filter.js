import { normalizeSearch } from './i18n/search-text.js'

export function filterPickerItems(items, query) {
  const needle = normalizeSearch(query)
  if (!needle) return items
  // A row may not have a name yet. Callers can also supply searchable
  // context, such as a folder path that need not take space in the list.
  const matches = (value) => normalizeSearch(value).includes(needle)
  return items.filter(({ name, searchText }) => matches(name) || matches(searchText))
}
