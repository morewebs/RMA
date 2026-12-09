import EndpointManager from './EndpointManager.jsx'
import { harnessName } from './harness-names.js'

export default function SettingsModelsSection({
  hidden,
  harnessList,
  reportEndpoints,
  headerSlot = null,
}) {
  const supported = (harnessList ?? []).filter((h) => h.custom_endpoint_supported)
  return (
    <section
      className="stg-section"
      id="stg-models"
      aria-labelledby="stg-title-models"
      data-stg="models"
      hidden={hidden}
    >
      <header className="stg-head">
        <h2 className="stg-title" id="stg-title-models">Model endpoints</h2>
        <p className="stg-lead">
          Custom model endpoints on this machine - a self-hosted gateway or a relay
          on this network that speaks an OpenAI-compatible models API. Keys stay in
          RMA's background service and are never shown again.
        </p>
      </header>
      {headerSlot}
      {supported.length === 0 ? (
        <div className="pn-list pn-list--tight">
          <div className="pn-row">
            <div>
              <div className="pn-name">No supported app</div>
              <div className="pn-detail">Custom endpoints need {harnessName('claude')}. Install it to add one.</div>
            </div>
          </div>
        </div>
      ) : (
        supported.map((h) => (
          <div key={h.id} data-stg={`models-${h.id}`}>
            <h3 className="stg-subhead">{harnessName(h.id)}</h3>
            <EndpointManager
              harness={h.id}
              onEndpoints={(list) => reportEndpoints(h.id, list)}
            />
          </div>
        ))
      )}
    </section>
  )
}
