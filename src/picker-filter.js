export function filterPickerItems(items, query) {
  const needle = query.trim().toLowerCase()
  if (!needle) return items
  // A row may not have a name yet. Callers can also supply searchable
  // context, such as a folder path that need not take space in the list.
  const matches = (value) => String(value ?? '').toLowerCase().includes(needle)
  return items.filter(({ name, searchText }) => matches(name) || matches(searchText))
}

// A sectioned list: each section with its rows and whether it is open. A
// search opens every section that holds a match and leaves out the rest, so a
// collapsed section never hides what was typed for.
export function pickerSections(items, groups, { collapsed = {}, searching = false } = {}) {
  return groups
    .map((group) => ({
      ...group,
      items: items.filter((item) => item.group === group.id),
      open: searching || !collapsed[group.id],
    }))
    .filter((section) => !searching || section.items.length > 0)
}

// What the arrow keys walk, in the order it is drawn: the section headers
// (while they can be toggled) and the rows of open sections.
export function pickerRows(sections, { searching = false } = {}) {
  return sections.flatMap((section) => [
    ...(searching ? [] : [{ section: section.id, open: section.open }]),
    ...(section.open ? section.items : []),
  ])
}
