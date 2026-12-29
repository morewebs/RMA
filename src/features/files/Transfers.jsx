// Files on their way, one line each, wherever the file manager is open.

import { useEffect } from 'react'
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

export default function Transfers({ works }) {
  const jobs = useStore(transfers, transfers.get)
  useEffect(() => {
    watching += 1
    return () => { watching -= 1 }
  }, [])
  if (!jobs.length && !works.length) return null
  return (
    <div className="fm-jobs">
      {jobs.map((job) => (
        <div className="fm-job" key={job.id} data-state={job.state}>
          <span className="fm-name pv" title={job.title}><span>{job.title}</span></span>
          <span className="fm-job-says" role={job.state === 'failed' ? 'alert' : undefined}>{says(job)}</span>
          {job.state === 'failed' && <button type="button" className="fm-act fm-act--quiet" onClick={() => transfers.retry(job.id)}>Try again</button>}
          <button type="button" className="fm-act fm-act--quiet" aria-label={`${job.state === 'failed' ? 'Dismiss' : 'Stop'} ${job.title}`} onClick={() => transfers.stop(job.id)}>{job.state === 'failed' ? 'Dismiss' : 'Stop'}</button>
          {job.state !== 'failed' && <span className="fm-job-bar" role="progressbar" aria-label={job.title} aria-valuemin={0} aria-valuemax={100} aria-valuenow={part(job)}><i style={{ transform: `scaleX(${part(job) / 100})` }} /></span>}
        </div>
      ))}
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
