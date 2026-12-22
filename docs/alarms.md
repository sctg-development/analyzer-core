# analyzer-alarms

Alarm logic that does not depend on the measured gas nor on the hardware. Pure functions, without
dependency.

| Item | Role |
|---|---|
| `Thresholds` | high and high-high thresholds, common hysteresis in percent |
| `HighAlarms` | state of the two alarms, `update(value, &thresholds)` |
| `relay_energised(alarm, fail_safe)` | electrical state of the relay that reports an alarm |

## Rules

* Raised strictly above the threshold, cleared strictly below `threshold x (1 - hysteresis / 100)`.
* High-high never comes without high, even with inverted thresholds.
* NaN changes nothing. A lost measurement is not a proof that the gas is gone: the product
  reports it by its own fault alarm.
* Fail-safe relay: energised while there is no alarm, hence released by an alarm, a power loss or
  a stopped program.

## What stays in the product

The names and the list of the alarms (measurement fault, end of tape...), the assignment of the
relays, the checking of the settings, the log of the transitions and the drivers.

Feature `serde` derives `Serialize` / `Deserialize` for `Thresholds` and `HighAlarms`.
