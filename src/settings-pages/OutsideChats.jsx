import { harnessName } from '../harness-names.js'
import Toggle from '../Toggle.jsx'
import Page from './Page.jsx'

/** `history` is the window's read of the chats other programs keep (state/use-native-catalog.js). */
export default function OutsideChats({ history }) {
  return (
    <Page
      id="native-history"
      title="Chats outside RMA"
      lead="Your sidebar can also list the chats you have in a terminal or an editor. The island shows them while they work."
    >
      {history?.sources.length > 0 ? (
        <div className="pn-list pn-list--tight">
          {history.sources.map((source) => (
            <div className="pn-row" key={source.id}>
              <div>
                <div className="pn-name">Show {harnessName(source.app)} history{source.label ? <> · <span className="pv">{source.label}</span></> : null}</div>
                <div className="pn-detail">{source.supported === false ? 'Only local chat folders are supported.'
                  : 'Shows past and new chats in your sidebar. History stays on this device.'}</div>
              </div>
              <Toggle checked={source.enabled} pending={history.pending}
                disabled={source.supported === false} label={'Show ' + harnessName(source.app) + ' history' + (source.label ? ' for ' + source.label : '')}
                onChange={() => history.configure([source.id], !source.enabled)} />
            </div>
          ))}
          {history.error && <p className="pn-detail" role="alert">Couldn’t change chat history settings. Try again.</p>}
        </div>
      ) : history?.revision != null && <p className="pn-empty">No chats from outside RMA were found on this computer.</p>}
    </Page>
  )
}
