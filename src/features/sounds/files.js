// The person's own sound files, one per cue, in this app's IndexedDB. Every
// window of the console shares it, the island too. Which cues have a file, and
// what it was called, is in the sound preferences (store.js).

const DB = 'openremote-sounds'
const STORE = 'files'

const done = (request) => new Promise((resolve, reject) => {
  request.onsuccess = () => resolve(request.result)
  request.onerror = () => reject(request.error)
})

export function createSoundFiles(idb) {
  let opening = null

  function open() {
    opening ??= (async () => {
      const request = idb.open(DB, 1)
      request.onupgradeneeded = () => request.result.createObjectStore(STORE)
      return done(request)
    })().catch((error) => {
      // Asked again next time, not refused for as long as the window is open.
      opening = null
      throw error
    })
    return opening
  }

  async function run(mode, act) {
    const transaction = (await open()).transaction(STORE, mode)
    const kept = new Promise((resolve, reject) => {
      transaction.oncomplete = resolve
      transaction.onerror = transaction.onabort = () => reject(transaction.error)
    })
    const [result] = await Promise.all([done(act(transaction.objectStore(STORE))), kept])
    return result
  }

  return {
    read: async (cue) => (await run('readonly', (files) => files.get(cue))) ?? null,
    write: (cue, bytes) => run('readwrite', (files) => files.put(bytes, cue)),
    remove: (cue) => run('readwrite', (files) => files.delete(cue)),
  }
}
