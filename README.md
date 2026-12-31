# analyzer-core

Building blocks shared by the SCTG gas analyzers (`rust-photoacoustic`, SPOTSULF): protocol
stacks, hardware abstractions and common logic that do not depend on a measurement principle.

| Crate | Purpose | Status |
|---|---|---|
| [`analyzer-modbus`](crates/analyzer-modbus) | Modbus slave core: PDU, RTU (RS-485) and TCP transports | extracted from SPOTSULF |
| [`analyzer-hal`](crates/analyzer-hal) | Hardware abstraction: ADS1115, MCP4728, HD44780/PCF8574 drivers on `embedded-hal` 1.0, virtual devices for tests | extracted from SPOTSULF |
| [`analyzer-outputs`](crates/analyzer-outputs) | Analog outputs: 4-20 mA / 0-10 V scaling, NAMUR NE43, fault action, two-point calibration | extracted from SPOTSULF |
| [`analyzer-alarms`](crates/analyzer-alarms) | Alarms: high / high-high with hysteresis, fail-safe relays | extracted from SPOTSULF |
| [`analyzer-panel`](crates/analyzer-panel) | Front panel of the range: state of an instrument, trend, web page, 20x4 display | written for both products |
| [`analyzer-furnace`](crates/analyzer-furnace) | Remote control of the zirconium conversion furnace, an accessory of some installations: Modbus RTU master | written for both products |
| [`debug-card`](crates/debug-card) | Program for the computer of a technician: prepares the SD card of an intervention on site | written for both products |

See [docs/README.md](docs/README.md) for the design manual and the [roadmap](docs/roadmap.md).

## Principles

* **No product knowledge.** A crate here never mentions spotsulf, photoacoustics or a
  register map: products plug their own data in through traits. One exception, on purpose:
  `analyzer-furnace` knows the registers of the furnace, which is the same accessory for every
  product. Two copies of its safety rules would end up different.
* **One folder is not a crate.** [`debug-image`](debug-image) holds the scripts that turn the disk image of a
  product into its debug image. They are here because `debug-card` writes what they read.
* **Developed to SIL expectations.** Line coverage is gated at 80 % in CI
  (`cargo llvm-cov --fail-under-lines 80`) and reported to Codecov. Negative paths
  (malformed input, hardware failures) are tested as much as the nominal ones.
* **Small and synchronous by default.** Plain threads, no async runtime, so the crates fit a
  small embedded Linux target. Async applications call them from a blocking task.

## Development

```sh
cargo test                       # all tests
cargo llvm-cov --summary-only    # coverage (needs: cargo install cargo-llvm-cov)
cargo clippy --all-targets -- -D warnings
```

## Licence

SCTG Development Non-Commercial License v1.0 (copyleft, see [LICENSE.md](LICENSE.md)): the
same licence as `rust-photoacoustic`. Any distributed modification must be shared under the
same terms.
