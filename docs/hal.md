# analyzer-hal

Hardware abstraction shared by the analyzers: what an application needs from the board, and
drivers for the chips both products use.

## Traits (what the application sees)

| Trait | Role |
|---|---|
| `AnalogFrontEnd` | `read_volts(channel)`: voltage at the signal source, any divider already compensated |
| `AnalogOutputs` | `set_code(index, code)` for 4-20 mA / 0-10 V outputs, `enable`, `loop_fault` |
| `LoopControl` | XTR111 enable / error-flag lines, separate from the DAC so the DAC driver stays a pure I2C driver |
| `RelayBank` | `set_relay(index, on)`; the electrical state, fail-safe logic stays in the application |
| `TextDisplay` | 20 x 4 character display: `init`, `show`, `set_backlight` |
| `Keypad` | `poll(timeout)` returning a `Key` (`ChannelKeypad` for injected / evdev keys, `NoKeypad`) |

`HalError` is deliberately coarse (I2C, GPIO, timeout, parameter, I/O): the supervisor only
needs to know that an access failed so it can raise an alarm and retry.

## Drivers

All drivers are generic over `embedded_hal::i2c::I2c` and `DelayNs`: the same code runs on the
Raspberry Pi (through a Linux I2C bus implementation) and against the virtual devices.

* `ads1115`: single-shot conversions, PGA selection, polling of the OS bit with a timeout,
  `Ads1115FrontEnd` adds divider compensation, oversampling and channel mapping.
* `mcp4728`: multi-write command, codes clamped to 12 bits; `DacOutputs` maps outputs 1 and 2
  to DAC channels A and B.
* `lcd`: HD44780 in 4-bit mode behind a PCF8574; only modified rows are rewritten, and the
  controller can be re-initialised at any time to recover from an electrical glitch.

Feature `serde` derives `Serialize` / `Deserialize` for configuration types (ADS1115 gain).

## Virtual devices (`testing` feature)

`FakeHd44780` + `LcdScreen`, `FakeAds1115` (input voltages from a closure, switchable bus
failure), `FakeMcp4728` + `DacProbe` and `NoDelay` implement the I2C traits at register
level. `virtual_lcd` and `virtual_outputs` assemble a driver on them. A product test reads
the screen or the DAC codes exactly as it would observe the board.

## Adding a driver

1. Write it generic over `I2c` / `DelayNs`; return `HalError`, never panic on bus data.
2. Add a virtual device to `testing` that behaves like the chip at register level.
3. Test the nominal path and the failures (bus error, no acknowledge, timeout, bad argument).
4. Keep line coverage at or above 80 % (CI gate).

## Not in this crate (yet)

The Raspberry Pi specifics (I2C bus object, GPIO outputs, evdev keyboard) stay in the
products. Providing a real native Linux I2C implementation here is the way to replace the
stub driver of rust-photoacoustic; see the [roadmap](roadmap.md).
