// Where to go on this machine: beside the list where there is room, else in a menu.

import { useMemo } from 'react'
import { Clock, Star, Trash } from '@phosphor-icons/react'
import { PlaceIcon } from './icons.jsx'
import { nameOf, samePath, shortPath } from './paths.js'

/** `[{ name, items: [{ key, name, path, hint, icon }] }]`, without what there is none of. */
export function usePlaceGroups({ places, projects, remembered, home }) {
  return useMemo(() => {
    const from = (list, icon) => list.map((path) => ({ key: path, name: nameOf(path), path, hint: shortPath(path, home), icon }))
    const known = [...projects, ...remembered.favourites.map((path) => ({ path }))]
    const recent = remembered.recent.filter((path) => !known.some((each) => samePath(each.path, path)) && !(places ?? []).some((each) => samePath(each.path, path)))
    return [
      { name: 'Favourites', items: from(remembered.favourites, <Star size={16} className="fm-icon" aria-hidden="true" />) },
      { name: 'Projects', items: projects.map(({ name, path }) => ({ key: path, name, path, hint: shortPath(path, home), icon: <PlaceIcon kind="open" /> })) },
      { name: 'Places', items: (places ?? []).map((place) => ({ key: place.path, name: place.name, path: place.path, hint: place.path, icon: <PlaceIcon kind={place.kind} /> })) },
      { name: 'Recent', items: from(recent.slice(0, 5), <Clock size={16} className="fm-icon" aria-hidden="true" />) },
    ].filter((group) => group.items.length)
  }, [places, projects, remembered, home])
}

export const BIN = { name: 'Bin', icon: <Trash size={16} className="fm-icon" aria-hidden="true" /> }

export default function Places({ groups, path, inBin, onGo, onBin, dropOn, dropping }) {
  return (
    <nav className="fm-side" aria-label="Places">
      {groups.map((group) => (
        <section key={group.name} aria-label={group.name}>
          <h3>{group.name}</h3>
          {group.items.map((item) => (
            <button type="button" key={item.key} className="fm-place" title={item.hint} aria-current={!inBin && path && samePath(item.path, path) ? 'location' : undefined}
              data-drop={dropping === item.path || undefined} {...dropOn(item.path)} onClick={() => onGo(item.path)}>
              {item.icon}<span className="pv">{item.name}</span>
            </button>
          ))}
        </section>
      ))}
      {groups.length > 0 && <button type="button" className="fm-place fm-place--bin" aria-current={inBin ? 'location' : undefined} onClick={onBin}>{BIN.icon}<span>{BIN.name}</span></button>}
    </nav>
  )
}
