import {
  Database, File, FileArchive, FileCode, FileHtml, FilePdf, FileText, FilmStrip, Folder, FolderOpen, HardDrive, House, ImageSquare, MusicNote,
} from '@phosphor-icons/react'
import { kindOf } from './rows.js'

const ICONS = {
  picture: ImageSquare, video: FilmStrip, sound: MusicNote, pdf: FilePdf, words: FileText, page: FileHtml, archive: FileArchive,
  program: File, database: Database, code: FileCode, text: FileText,
}

export function EntryIcon({ entry, size = 16 }) {
  const Icon = entry.folder ? Folder : ICONS[kindOf(entry.name)]
  return <Icon size={size} className={entry.folder ? 'fm-icon fm-icon--folder' : 'fm-icon'} weight={entry.folder ? 'fill' : 'regular'} aria-hidden="true" />
}

export function PlaceIcon({ kind, size = 16 }) {
  const Icon = kind === 'home' ? House : kind === 'disk' ? HardDrive : kind === 'open' ? FolderOpen : Folder
  return <Icon size={size} className="fm-icon" aria-hidden="true" />
}
