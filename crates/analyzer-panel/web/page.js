// Fills the component with the data of this instrument. A product with its own web site does the
// same thing with its own way to sign in.
import './analyzer-panel.js'

/** Seconds between two readings: the gas does not change faster. */
const PERIOD = 2
/** Readings between two trends, which gain one point per minute. */
const HISTORY_EVERY = 30

const view = document.querySelector('analyzer-panel')

/** Reads a file of the instrument. A silent network must not block the next reading. */
async function read(name) {
  const answer = await fetch(name, { signal: AbortSignal.timeout(5000), cache: 'no-store' })
  if (!answer.ok) throw new Error(`HTTP ${answer.status}`)
  return answer.json()
}

for (let turn = 0; ; turn += 1) {
  try {
    view.panel = await read('panel.json')
    const { model, site } = view.panel.identity
    // The tab must tell which instrument it shows: operators open several of them.
    document.title = [site, model].filter(Boolean).join(' - ')
    if (turn % HISTORY_EVERY === 0) view.history = await read('history.json')
  } catch {
    // The component notices by itself that nothing arrives any more. The trend is asked again
    // as soon as the instrument answers.
    turn = -1
  }
  await new Promise((resolve) => setTimeout(resolve, PERIOD * 1000))
}
