# analyzer-panel

What an operator sees must not depend on the measurement principle: whoever knows one analyzer of
the range can read the others. Each product fills a `Panel`, and this crate shows it.

```text
product state ──► Panel ──┬─► JSON ──► <analyzer-panel>   web page (en, fr, zh)
                          ├─► lcd::page                   20x4 character display (en, fr)
                          └─► History ──► JSON            trend of 24 hours
```

## What is common

| Shown | Meaning | Source |
|---|---|---|
| Identity | site, model, principle, serial number, version | product |
| Value | concentration, or a clear absence of value | product, then the rules below |
| Gas alarm | none, high, high-high | product, with `analyzer-alarms` |
| Condition | NE 107: `F` failure, `C` function check, `S` out of specification, `M` maintenance | product; the worst one is shown |
| Activity | what the channel is doing, in the words of the product | product |
| Details | what only this principle has: paper left, resonance frequency... | product |
| Messages | code of the manual, and what to do | product |

## Rules

* **No value rather than a false one.** `Panel::new` removes the value of a channel in failure, even
  if the product still has its last one. The alarm stays: a fault is no proof that the gas is gone.
* **Gas and instrument are separate.** An alarm never changes the condition, nor the opposite.
* **Colour means abnormal.** With nothing to report, the page is grey. A colour always comes with a
  word or a letter.
* **Old values look old.** After 10 seconds without news, the page turns grey under a red banner
  that gives the time of the last ones.
* **Read only.** Settings stay in the menus, the configuration or the protected site of the product.

## Conditions to use

| Situation | Condition |
|---|---|
| Sensor, converter or signal lost; no valid value | `Failure` |
| Calibration, manual test, start of a measurement | `FunctionCheck` |
| Range exceeded, temperature out of limits | `OutOfSpecification` |
| Consumable almost finished, cleaning due | `MaintenanceRequired` |
| Gas alarm alone | `Normal` |

## Web page

`assets` holds the files. Two ways to use them:

* **Product with a web site:** serve `analyzer-panel.js` and `analyzer-panel.css` in the same folder,
  include `<analyzer-panel lang="fr">`, and set its `panel` property every few seconds and `history`
  every minute. The site keeps its own way to sign in. `theme="light"` or `theme="dark"` follows the
  theme of the site; without it, the page follows the system.
* **Product without any:** feature `http`, `http::start(address, source, stop)`. No account and no
  encryption, as with Modbus TCP: only on the network of the installation. It answers `GET` and `HEAD`
  on six fixed names, with limits of size, time and number of visitors.

`schema` protects from a page and an instrument of different versions: increase `SCHEMA` in
`model.rs` and in `analyzer-panel.js` when the meaning of a field changes.

Try it with an invented instrument:

```sh
cargo run -p analyzer-panel --features http --example demo   # http://127.0.0.1:8090
```

## Trend

`History::record` is called every second or so. It keeps the mean and the maximum of each minute, so
that a short leak stays visible. A period without value is a hole, never a zero. The trend is in
memory only: a restart empties it.
