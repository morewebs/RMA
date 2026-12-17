import { accountFetch } from './account-session.js'

export async function webTeamsRequest(target, method, path, body, signal) {
  const timeout = AbortSignal.timeout(15000)
  const response = await accountFetch(target, '/teams' + path, {
    method,
    body,
    signal: signal ? AbortSignal.any([signal, timeout]) : timeout,
  })
  if (response.status === 204) return null
  const payload = await response.json().catch(() => null)
  if (!response.ok) {
    throw Object.assign(new Error(payload?.message || 'RMA Teams could not complete the request.'), {
      status: response.status,
      ...(typeof payload?.error === 'string' ? { code: payload.error } : {}),
    })
  }
  return payload
}
