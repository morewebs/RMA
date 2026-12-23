import { seg } from '../../shape.js'
import { consoleError } from '../../error-copy.js'
import { readState, readEntry } from './view.js'

// Creating or replacing the link waits for the Cloud, so it gets longer than
// a local read.
const CLOUD_WAIT = 45_000
// Stopping answers once the processes are gone, which some take their time over.
const STOP_WAIT = 45_000

export function createMachineMcpClient(api) {
  const post = (path, body = {}, options) => api.call('POST', `/machine-mcp/${path}`, body, options)
  return {
    read: async ({ limit, signal } = {}) =>
      readState(await api.call('GET', `/machine-mcp?activity_limit=${limit}`, null, { signal })),
    entry: async (id, signal) =>
      readEntry(await api.call('GET', `/machine-mcp/activity/${seg(id)}`, null, { signal })),
    turnOn: (allowCloudFeatures) =>
      post('turn-on', { allow_cloud_features: allowCloudFeatures }, { timeoutMs: CLOUD_WAIT }),
    turnOff: () => post('turn-off', {}, { timeoutMs: CLOUD_WAIT }),
    change: (settings) => api.call('PUT', '/machine-mcp/settings', settings, { timeoutMs: STOP_WAIT }),
    newLink: () => post('new-link', {}, { timeoutMs: CLOUD_WAIT }),
    disconnect: (clientId) => post('agents/disconnect', { client_id: clientId }, { timeoutMs: CLOUD_WAIT }),
    stop: (taskId) => post(`tasks/${seg(taskId)}/stop`, {}, { timeoutMs: STOP_WAIT }),
    stopAll: async () => {
      const answer = await post('stop-all', {}, { timeoutMs: STOP_WAIT })
      if (answer?.stopped === false) throw Object.assign(consoleError('some commands are still running'), { code: 'some_still_running' })
    },
    undo: async (id) => readEntry(await post(`activity/${seg(id)}/undo`)),
  }
}
