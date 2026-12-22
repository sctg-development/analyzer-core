# analyzer-modbus

A Modbus **slave** (server) core. It knows the protocol; it does not know what the registers
mean.

## Layers

| Module | Role |
|---|---|
| `pdu` | Decodes a request PDU, calls the model, encodes the response or exception. Transport independent. |
| `rtu` | Serial framing: CRC-16, frame assembly, slave addressing, broadcast, RS-485 direction through `SerialLink`. |
| `tcp` | MBAP framing, one thread per client (at most `MAX_CLIENTS`), cooperative shutdown. |

Supported function codes: 1, 2, 3, 4, 5, 6, 15, 16. Quantity limits follow the
specification (2000 bits, 125 registers read; 1968 coils, 123 registers written).

## The `DataModel` contract

The product implements `DataModel`: `read_bits`, `read_registers`, `write_bits`,
`write_registers`. Addresses are 0-based wire addresses. The model returns an `Exception`
for anything it refuses:

| Exception | When |
|---|---|
| 01 `IllegalFunction` | writes disabled, function not served |
| 02 `IllegalDataAddress` | outside a table, crossing a table boundary, not writable |
| 03 `IllegalDataValue` | value rejected by validation |
| 04 `ServerDeviceFailure` | the device could not apply a valid request |

Models with separate read-only tables override `read_discrete_inputs` (FC 2) and
`read_input_registers` (FC 4). By default FC 2 reads the coil table and FC 4 the holding
registers, which is the layout SPOTSULF uses.

Implementations run on the transport threads: they must be fast and non-blocking.

## RTU framing

A user-space Linux process cannot measure the 3.5-character silence reliably. The slave
therefore uses the **expected length** of each request, deduced from its function code (8
bytes for FC 1..6, `9 + byte count` for FC 15/16). Unknown function codes end at the next
silence and are answered with exception 01 if their CRC is valid. A silence discards an
incomplete frame, which resynchronises the receiver after line noise. Frames with a wrong
CRC or addressed to another slave are ignored; broadcast (address 0) is executed and never
answered.

## Testing

`tests/protocol.rs` drives the crate through its public API against an in-memory model:
every function code, every exception path, split / back-to-back / corrupted RTU frames, the
serve loop with a scripted link, and the TCP server (malformed MBAP header, client limit,
shutdown). Line coverage is above 95 %.

## Plugging a product in

* **SPOTSULF**: `ControllerModel` (the gen3 register map) implements `DataModel`;
  the RTU thread that reopens the UART when the operator changes the baud rate stays in the
  product and calls `rtu::serve` with a `reconfigure` closure.
* **rust-photoacoustic**: `PhotoacousticModbusServer` implements `DataModel` with separate
  input and holding registers, served over TCP. The server runs on its own threads beside the
  async application, which only sets the stop flag and joins the listener with
  `spawn_blocking`. Modbus RTU / RS-485 can be added with the same model.
