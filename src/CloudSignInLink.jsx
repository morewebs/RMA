// The Cloud sign-in link in full, for when the clipboard refused it.
export default function CloudSignInLink({ link, inRow = false }) {
  return (
    <div className={inRow ? 'pn-row' : 'cm-linkbox'}>
      <code className={inRow ? 'pn-command pn-sign-in-link' : 'cm-linktext'}>{link}</code>
    </div>
  )
}
