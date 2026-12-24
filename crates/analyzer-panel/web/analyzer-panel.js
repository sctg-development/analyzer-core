// Copyright (c) 2026 Ronan LE MEILLAT, SCTG Development
// SCTG Development Non-Commercial License, see LICENSE.md.
/**
 * Front panel common to the range, as a web component without any dependency.
 *
 *     <analyzer-panel lang="fr"></analyzer-panel>
 *     element.panel = await (await fetch('panel.json')).json()     // every few seconds
 *     element.history = await (await fetch('history.json')).json() // every minute
 *
 * Without `lang`, the language is the one of the browser. `theme="light"` or `theme="dark"` replaces
 * the choice of the system.
 *
 * The site around it only brings the data, and signs in if it must. The formats are those of
 * `Panel` and `History` in the Rust crate, which also provides this file: they always match.
 *
 * Every text comes from the instrument and is written with `textContent`: a name that contains
 * HTML is shown as it is, and never runs.
 */

/** Format understood by this file. */
const SCHEMA = 1

/** Seconds without news before the values are declared old. */
const STALE_AFTER = 10

/** Words of the panel. Those of the products come with the data. */
const WORDS = {
  en: {
    // "Normal" alone would be read as "no gas" beside an alarm.
    normal: 'Instrument OK', maintenance_required: 'Maintenance required', out_of_specification: 'Out of specification',
    function_check: 'Function check', failure: 'Failure', high: 'High alarm', high_high: 'High-high alarm',
    channel: 'Channel', noValue: 'No value', overRange: 'Above the range: the real value is higher',
    offline: 'No news from the instrument since', format: 'This page is too old for the instrument: reload it.',
    waiting: 'Waiting for the instrument…', trend: 'Trend', maximum: 'maximum', noTrend: 'The trend appears after a few minutes.',
    serial: 'No.', hours: 'h', minutes: 'min', now: 'now',
  },
  fr: {
    normal: 'Appareil en ordre', maintenance_required: 'Entretien nécessaire', out_of_specification: 'Hors spécifications',
    function_check: 'Contrôle en cours', failure: 'Défaut', high: 'Alarme haute', high_high: 'Alarme très haute',
    channel: 'Voie', noValue: 'Pas de valeur', overRange: 'Au-dessus de la gamme : la valeur réelle est plus élevée',
    offline: 'Aucune nouvelle de l’appareil depuis', format: 'Cette page est trop ancienne pour l’appareil : rechargez-la.',
    waiting: 'En attente de l’appareil…', trend: 'Tendance', maximum: 'maximum', noTrend: 'La tendance apparaît après quelques minutes.',
    serial: 'N°', hours: 'h', minutes: 'min', now: 'maintenant',
  },
  zh: {
    normal: '仪器正常', maintenance_required: '需要维护', out_of_specification: '超出规格',
    function_check: '功能检查', failure: '故障', high: '高报警', high_high: '高高报警',
    channel: '通道', noValue: '无数值', overRange: '超出量程：实际值更高',
    offline: '仪器无响应，自', format: '此页面版本过旧，请重新加载。',
    waiting: '正在等待仪器…', trend: '趋势', maximum: '最大值', noTrend: '趋势将在几分钟后显示。',
    serial: '编号', hours: '小时', minutes: '分钟', now: '现在',
  },
}

/** Letters of the NAMUR recommendation NE 107. */
const LETTERS = { maintenance_required: 'M', out_of_specification: 'S', function_check: 'C', failure: 'F' }

/**
 * Creates an element.
 *
 * @param name - Tag. Those of a drawing start with `svg:`.
 * @param attributes - Attributes. Empty ones are left out.
 * @param children - Elements and texts. Empty ones are left out, which allows `condition && ...`.
 */
function make(name, attributes = {}, ...children) {
  // Drawings live in another namespace: a plain `createElement` would show nothing.
  const element = name.startsWith('svg:')
    ? document.createElementNS('http://www.w3.org/2000/svg', name.slice(4))
    : document.createElement(name)
  for (const [key, value] of Object.entries(attributes)) {
    // `setAttribute` would write the word "undefined".
    if (value !== undefined && value !== null && value !== '') element.setAttribute(key, value)
  }
  // Zero is kept: it is a value, unlike the empty results of a condition.
  element.append(...children.filter((child) => child !== null && child !== undefined && child !== false && child !== ''))
  return element
}

/** Same digits as on the character display of the instruments. */
export function formatValue(value) {
  const size = Math.abs(value)
  const text = value.toFixed(size >= 1000 ? 0 : size >= 100 ? 1 : 2)
  // The noise around zero would show "-0.00".
  return Number(text) === 0 ? text.replace('-', '') : text
}

/** Name of a gas with its lowered digits: H2S becomes H₂S. Digits written that way are kept. */
function gasName(gas) {
  return gas.split(/(\d+)/).map((part) => (/^\d+$/.test(part) ? make('sub', {}, part) : part))
}

/** Highest value that the drawings of a channel must show. */
function drawingTop(channel, points) {
  // The thresholds are always in the drawing, or a distant value would look close to them.
  const highest = Math.max(0, channel.value ?? 0, channel.high_high ?? channel.high ?? 0, ...points.map((p) => p?.max ?? 0))
  return Math.max(channel.full_scale ?? 0, highest) || 1
}

class AnalyzerPanel extends HTMLElement {
  static observedAttributes = ['lang']

  // Private: the site can only give data, not change what is shown.
  #panel = null
  #history = null
  /** Instant of the last panel, on the clock of the browser: the one of the instrument may differ. */
  #received = Date.now()
  #timer = 0
  #root = this.attachShadow({ mode: 'open' })
  // Everything that is drawn again. The styles stay beside it, or each drawing would blink.
  #view = make('div')

  constructor() {
    super()
    // Beside this file, wherever the site put it.
    this.#root.append(make('link', { rel: 'stylesheet', href: new URL('analyzer-panel.css', import.meta.url).href }), this.#view)
  }

  /** State of the instrument. To be given again regularly, even when nothing changed. */
  set panel(panel) {
    this.#panel = panel
    this.#received = Date.now()
    this.#draw()
  }

  get panel() { return this.#panel }

  /** Trend of the last hours. Optional. */
  set history(history) {
    this.#history = history
    this.#draw()
  }

  connectedCallback() {
    this.#draw()
    // Nothing calls the component when the network is lost: it must look at its watch.
    this.#timer = setInterval(() => {
      if (this.#isStale() !== this.#view.classList.contains('stale')) this.#draw()
    }, 1000)
  }

  disconnectedCallback() { clearInterval(this.#timer) }

  attributeChangedCallback() { this.#draw() }

  #isStale() { return Date.now() - this.#received > STALE_AFTER * 1000 }

  /** Language of the attribute, or of the browser. */
  get #lang() {
    const wanted = (this.getAttribute('lang') || navigator.language).slice(0, 2)
    return wanted in WORDS ? wanted : 'en'
  }

  /** Text of a product in the language of the reader. */
  #text(text) { return text[this.#lang] || text.en }

  /** The whole panel is drawn again: it is small, and no part can then be forgotten. */
  #draw() {
    const words = WORDS[this.#lang]
    const panel = this.#panel
    const stale = this.#isStale()
    this.#view.className = stale ? 'stale' : ''
    this.#view.lang = this.#lang
    const offline = stale && make('p', { class: 'offline', role: 'alert' },
      `${words.offline} ${new Date(this.#received).toLocaleTimeString(this.#lang)}`)
    if (!panel) return this.#view.replaceChildren(offline || make('p', { class: 'soft' }, words.waiting))
    // Better nothing than data read the wrong way.
    if (panel.schema !== SCHEMA) return this.#view.replaceChildren(make('p', { class: 'offline', role: 'alert' }, words.format))

    const { model, principle, serial, site, version } = panel.identity
    this.#view.replaceChildren(
      ...[offline].filter(Boolean),
      make('header', {},
        make('div', {},
          make('h1', {}, site || model),
          make('p', { class: 'soft' }, [site && model, this.#text(principle), serial && `${words.serial} ${serial}`, version].filter(Boolean).join(' · '))),
        this.#condition(panel.condition),
        make('time', { class: 'soft' }, new Date(panel.time * 1000).toLocaleString(this.#lang))),
      make('section', { class: 'channels' }, ...panel.channels.map((channel) => this.#channel(channel, panel.channels.length > 1))),
      make('ul', { class: 'messages' }, ...panel.messages.map((message) => this.#message(message))))
  }

  /** Condition of NE 107: letter, colour and name. */
  #condition(condition) {
    return make('span', { class: `condition ${condition}` },
      LETTERS[condition] && make('span', { class: 'letter', 'aria-hidden': 'true' }, LETTERS[condition]),
      WORDS[this.#lang][condition])
  }

  #channel(channel, several) {
    const words = WORDS[this.#lang]
    const points = this.#history?.channels.find(({ id }) => id === channel.id)?.points ?? []
    // Never compared with zero, which is a normal concentration.
    const known = channel.value !== null
    const alarm = channel.alarm !== 'none'
    return make('article', { class: alarm ? channel.alarm : '' },
      make('div', { class: 'head' },
        make('h2', {}, ...gasName(channel.gas), several && ` · ${words.channel} ${channel.id}`),
        make('span', { class: 'soft' }, this.#text(channel.activity))),
      make('p', { class: 'value', title: known ? '' : words.noValue },
        known ? `${channel.over_range ? '>' : ''}${formatValue(channel.value)}` : '– – –', ' ', make('small', {}, channel.unit)),
      channel.over_range && make('p', {}, words.overRange),
      // Announced by the screen readers as soon as it appears.
      alarm && make('p', { class: `alarm ${channel.alarm}`, role: 'alert' }, words[channel.alarm]),
      channel.condition !== 'normal' && this.#condition(channel.condition),
      channel.full_scale && this.#scale(channel),
      this.#trend(channel, points),
      channel.details.length > 0 && make('dl', {}, ...channel.details.flatMap(({ label, value, unit }) => [
        make('dt', {}, this.#text(label)), make('dd', {}, `${value} ${unit}`.trim())])))
  }

  /** Position of the value between zero and the full scale, with the thresholds. */
  #scale(channel) {
    const at = (value) => Math.min(100, Math.max(0, (value / channel.full_scale) * 100))
    const marks = ['high', 'high_high'].filter((level) => channel[level] !== null)
    // Percentages instead of a view box: the texts keep their size whatever the width.
    return make('svg:svg', { class: 'scale', height: 26, 'aria-hidden': 'true' },
      make('svg:rect', { class: 'track', width: '100%', height: 8, rx: 2 }),
      make('svg:rect', { class: 'fill', width: `${at(channel.value ?? 0)}%`, height: 8, rx: 2 }),
      ...marks.map((level) => make('svg:line', { class: `mark-${level}`, x1: `${at(channel[level])}%`, x2: `${at(channel[level])}%`, y1: -3, y2: 11 })),
      make('svg:text', { y: 23 }, '0'),
      make('svg:text', { y: 23, x: '100%', 'text-anchor': 'end' }, `${channel.full_scale} ${channel.unit}`))
  }

  /** Mean of each period, with a band up to its maximum. A hole means that there was no value. */
  #trend(channel, points) {
    const words = WORDS[this.#lang]
    if (points.length < 2) return make('p', { class: 'soft' }, words.noTrend)
    // One unit per point: the browser stretches the drawing to the real width.
    const width = points.length - 1
    const height = 100
    const top = drawingTop(channel, points)
    const y = (value) => (height * (1 - Math.max(0, value) / top)).toFixed(1)
    // Consecutive points with a value. The others separate two lines.
    const runs = []
    points.forEach((point, x) => {
      if (point.mean === null) return
      if (x === 0 || points[x - 1].mean === null) runs.push([])
      runs.at(-1).push({ x, mean: y(point.mean), max: y(point.max) })
    })
    // A single point has no length: it is widened to stay visible.
    const line = (run, key) => (run.length > 1 ? run : [run[0], { ...run[0], x: run[0].x + 0.5 }]).map((p) => `${p.x} ${p[key]}`)
    const minutes = (points.length * this.#history.period_s) / 60
    const duration = minutes >= 120 ? `${Math.round(minutes / 60)} ${words.hours}` : `${Math.round(minutes)} ${words.minutes}`
    const highest = Math.max(...points.map((p) => p.max ?? -Infinity))
    const label = highest === -Infinity ? words.noValue : `${words.maximum} ${formatValue(highest)} ${channel.unit}`
    return make('div', {},
      make('div', { class: 'head soft' }, make('span', {}, `${words.trend} (${duration})`), make('span', {}, label)),
      make('svg:svg', { class: 'trend', viewBox: `0 0 ${width} ${height}`, height: 90, preserveAspectRatio: 'none', role: 'img', 'aria-label': `${words.trend}, ${label}` },
        make('svg:line', { class: 'axis', x2: width, y1: height, y2: height }),
        ...['high', 'high_high'].filter((level) => channel[level] !== null)
          .map((level) => make('svg:line', { class: 'threshold', x2: width, y1: y(channel[level]), y2: y(channel[level]) })),
        ...runs.map((run) => make('svg:path', { class: 'band', d: `M${line(run, 'max').join('L')}L${line(run, 'mean').reverse().join('L')}Z` })),
        ...runs.map((run) => make('svg:path', { class: 'mean', d: `M${line(run, 'mean').join('L')}` }))),
      make('div', { class: 'head soft' }, make('span', {}, `-${duration}`), make('span', {}, words.now)))
  }

  #message(message) {
    return make('li', {},
      message.condition !== 'normal' && this.#condition(message.condition),
      message.channel !== null && make('span', { class: 'soft' }, `${WORDS[this.#lang].channel} ${message.channel}`),
      message.code && make('code', {}, message.code),
      make('span', {}, this.#text(message.text)))
  }
}

// The same page can load this file twice, for example during the development of a site.
if (!customElements.get('analyzer-panel')) customElements.define('analyzer-panel', AnalyzerPanel)
