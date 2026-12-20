function SampleCues() {
  return (
    <div className="pn-list pn-list--tight">
      <div className="pn-row" data-stg="sample-volume">
        <div><div className="pn-name">Cue volume</div></div>
      </div>
      <div className="pn-row" data-stg="sample-quiet">
        <div><div className="pn-name">Quiet hours</div></div>
      </div>
    </div>
  )
}

export default { sample: SampleCues }
