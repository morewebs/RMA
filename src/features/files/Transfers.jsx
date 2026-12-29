// Files on their way, one line each, wherever the file manager is open.

import { useEffect, useState } from 'react'
import { itemsWord, sizeWord } from './rows.js'
import { transfers } from './transfers.js'
import { useStore } from './use-store.js'

let watching = 0
/** Whether a failure is on screen already, or has to be told in a notice. */
export const seesTransfers = () => watching > 0

const part = (job) => (job.size ? Math.min(100, Math.floor((job.bytes / job.size) * 100)) : 0)

function says(job) {
  if (job.state === 'waiting') return 'Waiting for the machine. It goes on by itself.'
  if (job.state === 'failed') {
    const [first] = job.problems
    return `${job.failed > 1 ? `${itemsWord(job.failed)} did not arrive. ` : ''}${first?.name && job.count > 1 ? `${first.name}: ` : ''}${first?.message ?? ''}`
  }
  if (!job.size) return job.count ? itemsWord(job.count) : 'Looking through it'
  return `${sizeWord(job.bytes)} of ${sizeWord(job.size)}`
}

// One that is over in a moment is not worth a line that comes and goes.
const SLOW_MS = 400
function Job({ job }) {
  const [slow, setSlow] = useState(false)
  useEffect(() => {
    const timer = setTimeout(() => setSlow(true), SLOW_MS)
    return () => clearTimeout(timer)
  }, [])
  const failed = job.state === 'failed'
  if (!slow && !failed) return null
  return (
    <div className="fm-job" data-state={job.state}>
      <span className="fm-name pv" title={job.title}><span>{job.title}</span></span>
      <span className="fm-job-says" role={failed ? 'alert' : undefined}>{says(job)}</span>
      {failed && <button type="button" className="fm-act fm-act--quiet" onClick={() => transfers.retry(job.id)}>Try again</button>}
      <button type="button" className="fm-act fm-act--quiet" aria-label={`${failed ? 'Dismiss' : 'Stop'} ${job.title}`} onClick={() => transfers.stop(job.id)}>{failed ? 'Dismiss' : 'Stop'}</button>
      {!failed && <span className="fm-job-bar" role="progressbar" aria-label={job.title} aria-valuemin={0} aria-valuemax={100} aria-valuenow={part(job)}><i style={{ transform: `scaleX(${part(job) / 100})` }} /></span>}
    </div>
  )
}

export default function Transfers({ works }) {
  const jobs = useStore(transfers, transfers.get)
  useEffect(() => {
    watching += 1
    return () => { watching -= 1 }
  }, [])
  if (!jobs.length && !works.length) return null
  return (
    <div className="fm-jobs">
      {jobs.map((job) => <Job key={job.id} job={job} />)}
      {works.map((work) => (
        <div className="fm-job" key={`work-${work.id}`}>
          <span className="fm-name pv"><span>{work.title}</span></span>
          <span className="fm-job-says">{work.files ? itemsWord(work.files) : ''}{work.bytes ? `, ${sizeWord(work.bytes)}` : ''}</span>
          <button type="button" className="fm-act fm-act--quiet" aria-label={`Stop: ${work.title}`} onClick={work.stop}>Stop</button>
        </div>
      ))}
    </div>
  )
}
