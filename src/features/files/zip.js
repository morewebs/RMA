// A zip of files as they are, without making them smaller: what a browser is
// given when several files or a folder are downloaded.

const TABLE = Uint32Array.from({ length: 256 }, (_, n) => {
  let c = n
  for (let k = 0; k < 8; k += 1) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1
  return c >>> 0
})

export function crc32(parts) {
  let c = 0xffffffff
  for (const part of parts) for (let i = 0; i < part.length; i += 1) c = TABLE[(c ^ part[i]) & 0xff] ^ (c >>> 8)
  return (c ^ 0xffffffff) >>> 0
}

function dosTime(ms) {
  const date = new Date(ms || Date.UTC(1980, 0, 1))
  const year = Math.min(Math.max(date.getFullYear(), 1980), 2107)
  return {
    time: (date.getHours() << 11) | (date.getMinutes() << 5) | (date.getSeconds() >> 1),
    date: ((year - 1980) << 9) | ((date.getMonth() + 1) << 5) | date.getDate(),
  }
}

const record = (fields) => {
  const bytes = new DataView(new ArrayBuffer(fields.reduce((sum, [size]) => sum + size, 0)))
  let at = 0
  for (const [size, value] of fields) {
    if (size === 2) bytes.setUint16(at, value, true)
    else bytes.setUint32(at, value, true)
    at += size
  }
  return new Uint8Array(bytes.buffer)
}

/** `items` are `{ names, parts, modified }`, or `{ names, folder: true }`. */
export function zipOf(items) {
  const out = []
  const index = []
  let at = 0
  let listed = 0
  const put = (bytes) => { out.push(bytes); at += bytes.length }
  for (const { names, parts = [], modified = 0, folder = false } of items) {
    const name = new TextEncoder().encode(names.join('/') + (folder ? '/' : ''))
    const size = parts.reduce((sum, part) => sum + part.length, 0)
    const { time, date } = dosTime(modified)
    // Version 2.0, names in UTF-8, stored.
    const shared = [[2, 20], [2, 0x0800], [2, 0], [2, time], [2, date], [4, crc32(parts)], [4, size], [4, size], [2, name.length], [2, 0]]
    index.push(record([[4, 0x02014b50], [2, 20], ...shared, [2, 0], [2, 0], [2, 0], [4, folder ? 0x10 : 0], [4, at]]), name)
    put(record([[4, 0x04034b50], ...shared]))
    put(name)
    for (const part of parts) put(part)
    listed += 1
  }
  const start = at
  for (const bytes of index) put(bytes)
  put(record([[4, 0x06054b50], [2, 0], [2, 0], [2, listed], [2, listed], [4, at - start], [4, start], [2, 0]]))
  return new Blob(out, { type: 'application/zip' })
}
