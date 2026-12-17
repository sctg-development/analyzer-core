# Architecture

## Layout

```
analyzer-core/
├── Cargo.toml                 workspace
└── crates/
    ├── analyzer-modbus/       Modbus slave core
    └── analyzer-hal/          hardware abstraction (I2C drivers, display, keypad traits)
```

## Design rules

1. **Traits at the boundary.** A crate defines what it needs from the product as a trait
   (for Modbus: `DataModel`) and never imports product code.
2. **Synchronous core.** Threads and blocking I/O; no runtime dependency. This keeps the
   crates usable on the Raspberry Pi and testable without an executor.
3. **Errors are values.** Public functions return `Result`; no panics on external input
   (bytes from a bus, files, configuration).
4. **Coverage gate.** 80 % line coverage in CI. Tests live in `crates/*/tests` (black box,
   through the public API) and next to the code for private helpers.
5. **Licence.** SCTG Non-Commercial (copyleft). Code extracted from a product keeps its
   history of intent in the commit message that moved it.

## Using a crate from a product

The intended mechanism is a git submodule of this repository in each product (the same way
`_sensitive_datas` is used), with a path dependency:

```toml
analyzer-modbus = { path = "analyzer-core/crates/analyzer-modbus" }
```

Both products then pin an exact version of the common code. The repository must be readable
by the products' CI; `rust-photoacoustic` is public, so this repository has to be public too
before that product can depend on it.
