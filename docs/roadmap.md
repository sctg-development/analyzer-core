# Roadmap

Order of extraction, by value and risk. "From" is the code to move.

| # | Crate | From | Gain |
|---|---|---|---|
| 1 | `analyzer-modbus` | SPOTSULF `src/modbus/{pdu,rtu,tcp}.rs` | **done**: RTU/RS-485 and a tested core for rust-photoacoustic |
| 2 | `analyzer-hal` | SPOTSULF `src/hal/{ads1115,mcp4728,lcd}.rs` on `embedded-hal` 1.0 | **done** (drivers, traits, virtual devices); still to do: the Raspberry Pi bus (`rppal`/native I2C) and the CP2112 bridge as `embedded_hal::i2c::I2c`. Replaces the async `I2CBusDriver` of rust-photoacoustic; the CP2112 driver becomes an `embedded_hal::i2c::I2c` implementation |
| 3 | `analyzer-outputs` | SPOTSULF `src/outputs.rs` | **done**: 4-20 mA / 0-10 V scaling, NAMUR NE43, fault values, two-point calibration: rust-photoacoustic has no analog output |
| 4 | `analyzer-alarms` | SPOTSULF `src/alarms.rs` | **done**: levels with hysteresis and fail-safe relays; the list of alarms stays in the product. rust-photoacoustic still uses plain thresholds in its action nodes |
| 5 | `analyzer-config` | SPOTSULF `src/config.rs`, `settings.rs`, `storage.rs` | atomic writes, duplicate-GPIO rejection, one format (TOML) |
| 6 | `analyzer-panel` | new code | **done**: same screen for every analyzer of the range. SPOTSULF had no web page, rust-photoacoustic no local display |
| 7 | `analyzer-sim` | SPOTSULF `src/sim`, rust-photoacoustic `simulated_photoacoustic.rs` | shared scenario machinery |
| 8 | `analyzer-furnace` | new code | **done**: Modbus RTU master of the zirconium conversion furnace, used by both products. Not tried on a real bus yet |
| 9 | `debug-card` | new code | **done**: SD card of an intervention on site, with the scripts of `debug-image`. Never used on a real Raspberry Pi nor through a real tunnel yet |

## Known constraints

* Publication: the repository must be public for rust-photoacoustic to depend on it, so the
  extracted code becomes public before SPOTSULF itself is open-sourced. Only generic,
  product-independent code is moved.
* The native I2C driver of rust-photoacoustic is a stub; step 2 is the natural place to
  provide a real one.
