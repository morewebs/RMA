// The message a dropped file is mailed in. The mail app sends it, so no key is
// needed and nothing leaves until the person sends it there. Pure.

import { t } from '../../i18n/index.js'
import { dropError } from './upload.js'

export function mailMessage({ to = '', subject = '', body = '' }, name) {
  if (!to.trim()) return { error: t('Add a recipient.') }
  return { to: to.trim(), subject: subject.trim() || name || t('File'), body }
}

export const mailError = (code) => (code === 'no-mail-app'
  ? t('No mail app is set up on this computer.')
  : dropError(code))
