// Everything Files keeps on this device goes with the account it was for.

import { drafts } from './drafts.js'
import { filesMemory, forgetLeft } from './memory.js'
import { forgetFolders } from './use-folder.js'
import { forgetProjects } from './use-projects.js'

export function forgetFiles() {
  filesMemory.forget()
  forgetLeft()
  drafts.forget()
  forgetFolders()
  forgetProjects()
}
