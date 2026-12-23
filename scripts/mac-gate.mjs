// Waits for the Mac work, and lets everything else go on without it when
// GitHub has no Mac to give.
//
// GitHub drops a job that no hosted Mac picks up and calls that a failure of
// the run it is in. So the Mac jobs are in a workflow of their own (mac.yml),
// started by the same push, and a small Linux job waits here for the answer:
//
//   the Mac jobs passed           -> exit 0, available=1
//   a Mac ran them and they failed -> exit 1
//   no Mac came in WAIT_MINUTES   -> that run is cancelled; exit 0, available=0
//
//   node scripts/mac-gate.mjs         waits for this push's mac.yml run
//   node scripts/mac-gate.mjs --own   watches the Mac jobs of this very run
//                                     (apple.yml) and cancels it when no Mac
//                                     comes, before GitHub fails it
//
// Needs GH_TOKEN with `actions: write`; a fork's pull request has only read,
// and then the waiting run is left for GitHub to drop.
import { appendFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

/// GitHub has dropped waiting jobs after as little as 23 minutes.
export const WAIT_MINUTES = 20
const POLL_MS = 30_000
/// The other workflow starts from the same event, so its run is there within
/// moments. One that never appears is a mistake in the workflow, not a Mac
/// shortage.
const APPEAR_MS = 5 * 60_000

const ran = (job) => Boolean(job.runner_name) || job.status === 'in_progress'

/// What the Mac jobs say: 'wait', 'passed', 'failed' or 'no-mac'.
export function verdict(jobs, waitedMs) {
  const mac = jobs.filter((job) => job.conclusion !== 'skipped')
  const bad = (job) => job.status === 'completed' && job.conclusion !== 'success'
  if (mac.some((job) => bad(job) && (ran(job) || job.conclusion !== 'cancelled'))) return 'failed'
  // One that has a Mac is always heard out.
  if (mac.some((job) => ran(job) && job.status !== 'completed')) return 'wait'
  if (mac.some(bad)) return 'no-mac'
  if (mac.length > 0 && mac.every((job) => job.status === 'completed')) return 'passed'
  return waitedMs >= WAIT_MINUTES * 60_000 ? 'no-mac' : 'wait'
}

const env = process.env
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))

async function api(path, method = 'GET', body) {
  let error
  for (const delay of [0, 5_000, 15_000, 30_000]) {
    await sleep(delay)
    try {
      const res = await fetch(`https://api.github.com/repos/${env.GITHUB_REPOSITORY}/actions/${path}`, {
        method,
        headers: { authorization: `Bearer ${env.GH_TOKEN}`, accept: 'application/vnd.github+json' },
        body: body && JSON.stringify(body),
      })
      if (res.ok) return res.status === 200 ? await res.json() : null
      error = new Error(`${method} ${path}: HTTP ${res.status}`)
      if (res.status < 500 && res.status !== 429) break
    } catch (e) {
      error = e
    }
  }
  throw error
}

const jobsOf = async (run) => (await api(`runs/${run}/jobs?per_page=100`)).jobs

async function cancel(run) {
  try {
    await api(`runs/${run}/cancel`, 'POST')
  } catch (e) {
    console.log(`the waiting run is left as it is: ${e.message}`)
  }
}

/// The mac.yml run for this push, pull request, tag or manual run.
async function macRun() {
  const since = Date.now()
  const manual = env.GITHUB_EVENT_NAME === 'workflow_dispatch'
  if (manual) {
    await api('workflows/mac.yml/dispatches', 'POST', {
      ref: env.GITHUB_REF,
      inputs: { build: String(env.MAC_BUILD === '1') },
    })
  }
  const query = new URLSearchParams({ event: env.GITHUB_EVENT_NAME, head_sha: env.MAC_SHA, branch: env.MAC_BRANCH })
  while (Date.now() - since < APPEAR_MS) {
    const { workflow_runs: runs } = await api(`workflows/mac.yml/runs?${query}`)
    const run = runs.find((r) => !manual || Date.parse(r.created_at) >= since - 60_000)
    if (run) return run
    await sleep(10_000)
  }
  throw new Error('mac.yml has no run for this commit')
}

async function gate() {
  const run = await macRun()
  console.log(`the Mac run: ${run.html_url}`)
  // "Re-run failed jobs" here asks for the Mac again too.
  if (Number(env.GITHUB_RUN_ATTEMPT) > 1 && run.status === 'completed' && run.conclusion !== 'success') {
    await api(`runs/${run.id}/rerun-failed-jobs`, 'POST')
    while ((await api(`runs/${run.id}`)).run_attempt === run.run_attempt) await sleep(5_000)
  }
  const start = Date.now()
  for (;;) {
    const answer = verdict(await jobsOf(run.id), Date.now() - start)
    if (answer === 'wait') {
      await sleep(POLL_MS)
      continue
    }
    if (answer === 'failed') {
      console.log(`::error::the Mac jobs failed: ${run.html_url}`)
      process.exit(1)
    }
    if (answer === 'no-mac') {
      await cancel(run.id)
      console.log('::notice::GitHub had no Mac for this run, so the Mac part is skipped')
    }
    if (env.GITHUB_OUTPUT) appendFileSync(env.GITHUB_OUTPUT, `available=${answer === 'passed' ? 1 : 0}\nrun=${run.id}\n`)
    return
  }
}

async function own() {
  const start = Date.now()
  for (;;) {
    const jobs = (await jobsOf(env.GITHUB_RUN_ID)).filter((job) => job.name !== 'no mac')
    const answer = verdict(jobs, Date.now() - start)
    if (answer === 'no-mac') {
      console.log('::notice::GitHub had no Mac for this run, so it is cancelled')
      return cancel(env.GITHUB_RUN_ID)
    }
    // Every job has its Mac, or a real failure is already on the run.
    if (answer !== 'wait' || jobs.every(ran)) return
    await sleep(POLL_MS)
  }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  await (process.argv.includes('--own') ? own() : gate())
}
