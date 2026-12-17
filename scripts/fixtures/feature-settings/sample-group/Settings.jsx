function SampleTab() {
  return (
    <div className="pn-list pn-list--tight">
      <div className="pn-row" data-stg="sample-group-switch">
        <div><div className="pn-name">Sample switch</div></div>
      </div>
    </div>
  )
}

function MoreSamples() {
  return <p className="pn-detail">Nothing more.</p>
}

export default {
  'sample-group': SampleTab,
  'sample-group-more': MoreSamples,
}
