// Which of a machine's open ports are someone's site, and how each is named.

/** Below this only system services listen, apart from the web's own two. */
const SYSTEM = 1024
const WEB = new Set([80, 443])

const lastPart = (folder) => folder.split(/[\\/]/).filter(Boolean).at(-1) ?? folder

/**
 * `ports` is a machine's `GET /machine/ports`. A program that belongs to a
 * folder is a project's site and goes by that folder's name.
 */
export function sitesOf(ports) {
  const sites = []
  const others = []
  for (const { port, program, folder } of ports) {
    if (port < SYSTEM && !WEB.has(port)) continue
    const where = `Port ${port}`
    if (folder) sites.push({ port, title: lastPart(folder), about: program ? `${where} · ${program}` : where })
    else others.push({ port, title: program ?? where, about: program ? where : 'Another account\u2019s program' })
  }
  return { sites, others }
}
