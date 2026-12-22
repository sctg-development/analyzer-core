# analyzer-outputs

From a measured value to the code of the DAC that drives a 4-20 mA loop or a 0-10 V output. The
crate is pure computation, without dependency: it does not write the DAC.

| Type | Content | Decided by |
|---|---|---|
| `OutputSpec` | ends of the scale, measurement range, fault levels, nominal codes | the board |
| `Scaling` | values of the two ends, fault action, calibrated codes | the operator |

## Computation

1. Linear conversion of the value between the ends of the scale. A reversed scale is allowed.
2. Clamping to the measurement range. With NAMUR NE43, a measurement stays within 3.8..20.5 mA,
   so that it is never taken for a fault.
3. Interpolation between the two calibrated codes, extended outside of the scale for the fault
   levels.

## Fault

`target_code` applies the fault action when the source is in fault, before the first value, and
when the value is NaN or infinite.

| Action | 4-20 mA | 0-10 V |
|---|---|---|
| `Low` (default) | 3.6 mA | 0 V, not distinct from a measured zero |
| `High` | 21 mA | 10 V, not distinct from a full scale |
| `Hold` | last code | last code |

## Plugging a product in

* Define one constant `OutputSpec` per kind of output. A board that cannot reach the NE43 levels
  overrides `measurement_range`, `fault_low` and `fault_high`: keep the fault levels outside of
  the measurement range, otherwise a fault looks like a measurement.
* Keep the choice of the source (channel, quantity) in the product.
* Write the code with a driver such as `analyzer_hal::mcp4728`.

Feature `serde` derives `Serialize` / `Deserialize` for `Scaling` and `FaultAction`.
