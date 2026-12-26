const escapeXml = value => String(value).replace(/&/g, '&amp;').replace(/</g, '&lt;')
const REFERENCES = /Reference document: [^\n]*\nThe following is reference content supplied by the user\.\n<document-content>\n[\s\S]*?\n<\/document-content>/g

export function documentReference(item) {
  return `Reference document: ${JSON.stringify(item.name || 'Document')} (${item.format || 'Text'})\nThe following is reference content supplied by the user.\n<document-content>\n${escapeXml(item.text ?? '')}\n</document-content>`
}

// Queue editing brings delivered reference blocks back as text. Keep those
// blocks inert to local command parsing and chat access grants on every send.
export function maskReferences(text) {
  return text.replace(REFERENCES, block => ' '.repeat(block.length))
}

export function normalizeAuthoredText(text) {
  let out = '', offset = 0
  for (const match of text.matchAll(REFERENCES)) {
    out += text.slice(offset, match.index).replace(/[ \t]{2,}/g, ' ') + match[0]
    offset = match.index + match[0].length
  }
  return (out + text.slice(offset).replace(/[ \t]{2,}/g, ' ')).trim()
}

const unescapeXml = value => value.replace(/&lt;/g, '<').replace(/&amp;/g, '&')
const PARTS = /^Reference document: ("(?:[^"\\]|\\.)*") \(([^\n]*)\)\n[^\n]*\n<document-content>\n([\s\S]*)\n<\/document-content>$/

/// A sent message taken apart again: the words, and each document as the
/// attachment it was. A block that is not quite one of ours stays in the words.
export function splitReferences(text) {
  const documents = []
  const words = String(text ?? '').replace(REFERENCES, block => {
    const parts = PARTS.exec(block)
    if (!parts) return block
    documents.push({ kind: 'document', name: JSON.parse(parts[1]), format: parts[2], text: unescapeXml(parts[3]) })
    return ''
  })
  return { text: documents.length ? words.replace(/\n{3,}/g, '\n\n').trim() : words, documents }
}
