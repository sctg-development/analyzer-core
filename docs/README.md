# analyzer-core design manual

| Document | Content |
|---|---|
| [architecture.md](architecture.md) | Workspace layout, design rules, how products depend on the crates |
| [modbus.md](modbus.md) | `analyzer-modbus`: layers, the `DataModel` contract, RTU framing, TCP, testing |
| [hal.md](hal.md) | `analyzer-hal`: traits, drivers, virtual devices, how to add a driver |
| [outputs.md](outputs.md) | `analyzer-outputs`: scaling, NAMUR NE43, fault action, calibration |
| [alarms.md](alarms.md) | `analyzer-alarms`: thresholds, hysteresis, fail-safe relays |
| [panel.md](panel.md) | `analyzer-panel`: what every analyzer of the range shows, and how |
| [furnace.md](furnace.md) | `analyzer-furnace`: remote control of the conversion furnace, what it guarantees and what it does not |
| [card.md](card.md) | `boot-screen` and `card`: external screen and access of a card in production |
| [debug-card.md](debug-card.md) | `debug-card` and `debug-image`: how a card is made, opened and closed, what protects it |
| [debug-intervention.md](debug-intervention.md) | **For the technician**: an intervention with a debug card, step by step |
| [roadmap.md](roadmap.md) | Crates to extract next, with the source code they come from |

Update the relevant document in the same commit as any change to a crate's architecture,
public interface or behaviour.
