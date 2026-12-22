// Guard tests read source and match the English on screen. This gives them the
// source as it reads without the translation calls, so wrapping copy in t()
// does not change what they look for.

const LITERAL = String.raw`('(?:[^'\\\n]|\\.)*'|"(?:[^"\\\n]|\\.)*"|${'`'}(?:[^${'`'}\\$]|\\.|\$(?!\{))*${'`'})`
const VARS = String.raw`(?:,\s*\{(?:[^{}]|\{[^{}]*\})*\}\s*)?,?\s*`
const CALL = String.raw`(?<![\w$.])(?:t|N_)\(\s*${LITERAL}\s*${VARS}\)`

const IN_BRACES = new RegExp(String.raw`(=?)\{\s*${CALL}\s*\}`, 'g')
const BARE = new RegExp(CALL, 'g')

const bare = (literal) => literal.slice(1, -1).replace(/\\(['"`])/g, '$1')

export function readableSource(text) {
  return text
    // {t('X')} is JSX text, or a quoted attribute after `=`.
    .replace(IN_BRACES, (_, equals, literal) => (equals ? `="${bare(literal)}"` : bare(literal)))
    .replace(BARE, (_, literal) => literal)
}
