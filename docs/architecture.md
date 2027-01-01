# Architecture

## Layout

```
analyzer-core/
├── Cargo.toml                 workspace
├── card/                      scripts that give a production image its external screen and its access, used by the CI of each product
├── debug-image/               scripts that make the debug image of a product, used by its CI
└── crates/
    ├── analyzer-modbus/       Modbus slave core
    ├── analyzer-hal/          hardware abstraction (I2C drivers, display, keypad traits)
    ├── analyzer-outputs/      analog output logic (scaling, NE43, fault, calibration)
    ├── analyzer-alarms/       alarm logic (thresholds, hysteresis, fail-safe relays)
    ├── analyzer-panel/        front panel of the range (state, trend, web page, 20x4 display)
    ├── analyzer-furnace/      master of the conversion furnace, an accessory common to the range
    ├── boot-screen/           picture of the product on an external screen, in place of the messages of Linux
    └── debug-card/            program for the computer of a technician, never part of an instrument
```

## Design rules

1. **Traits at the boundary.** A crate defines what it needs from the product as a trait
   (for Modbus: `DataModel`) and never imports product code. `analyzer-furnace` is the only crate
   that knows a device by its registers: the furnace is an accessory of the range, not a product.
2. **Synchronous core.** Threads and blocking I/O; no runtime dependency. This keeps the
   crates usable on the Raspberry Pi and testable without an executor.
3. **Errors are values.** Public functions return `Result`; no panics on external input
   (bytes from a bus, files, configuration).
4. **Coverage gate.** 80 % line coverage in CI. Tests live in `crates/*/tests` (black box,
   through the public API) and next to the code for private helpers.
5. **Licence.** SCTG Non-Commercial (copyleft). Code extracted from a product keeps its
   history of intent in the commit message that moved it.

## Using a crate from a product

The repository is public, so a product depends on a crate through a git dependency pinned to
an exact revision (never a branch), which makes builds reproducible and lets CI fetch it
without extra steps:

```toml
analyzer-modbus = { git = "https://github.com/sctg-development/analyzer-core", rev = "<commit>" }
analyzer-hal    = { git = "https://github.com/sctg-development/analyzer-core", rev = "<commit>", features = ["serde"] }
```

To work on a crate and a product together, point the dependency at a local checkout with a
`[patch]` section in the product (not committed):

```toml
[patch."https://github.com/sctg-development/analyzer-core"]
analyzer-hal = { path = "../analyzer-core/crates/analyzer-hal" }
```
