# analyzer-furnace

Some installations convert the gas in a zirconium furnace before the analyzer. The furnace has its
own controller, protections and panel. This crate makes an analyzer its Modbus RTU **master**: it
reads, sets, stops, and *asks* for a start. **A person in front of the furnace gives the start.**

```text
screens ──submit()──► Furnace (handle) ──► Client ──frames──► SerialLink ──► RS-485 ──► furnace
        ◄─snapshot()─                     (no I/O)            given by the product
```

| Module | Role |
|---|---|
| `protocol` | registers, limits, frames, faults, exactly as the manual of the furnace gives them |
| `client` | state machine: next message, retries, lost link, life of a command. No thread, port or clock |
| `service` | thread that joins the client to a `SerialLink` |
| `texts` | page and menu of the furnace: words, order, units, messages. The same on every analyzer |
| `messages` | messages and details for `analyzer-panel`, in its three languages |
| `simulation` | furnace in memory, for the simulated modes and the tests |

## What the product provides

1. A **factory** setting that makes the furnace exist. Off by default: no menu, page or route then.
   Neither the operator nor the network may change it.
2. The serial port: 8 bits, even parity, 1 stop bit, 9600, 19200 or 38400, and the direction of its
   transceiver. The furnace needs a port of its own: a port that serves a supervisor as a slave cannot
   be a master as well.
3. The local time, for the clock of the furnace, which has no battery. `None` if it is unknown.
4. The screens, drawn from `texts::View` and nothing else, see below.

```rust,ignore
let furnace = Furnace::new(address);
furnace.start(Box::new(open_port), local_time, stop)?;
furnace.submit(Command::Start { target_c: 400 })?;
furnace.snapshot(); // link, status, settings, start_blocker, last_command
```

## One page for the whole range

`View::new(&snapshot)` gives the whole page: state, values, message, menu, reason of a refusal. A
product draws it and adds no word, so that an operator who knows one analyzer knows them all.

* **English words are the ones of the panel of the furnace**: `READY`, `START ASKED`, `PROBE`,
  `SET-POINT`, `NOW GOING TO`, `TIME LEFT`, `REMOTE START`. A test cannot check it, because the furnace is in
  another repository: compare them when its panel changes.
* **Order of the values**: PROBE, POWER, SET-POINT, NOW GOING TO, TUBE. In whole °C and W.
* **Order of the menu**: ask for a start (with the present set-point), set-point, stop.
* The number of minutes and the time left are the ones of the furnace, never a constant.
* A word has at most 20 characters. `plain` and `wrap` adapt a text to a character display.
* English, French and Chinese are here. A product with more languages translates `Phrase::key`
  (`Word::ALL` and `LONG_KEYS` give the list).
* **Same names in the configuration**: section `furnace`, keys `enabled`, `address`, `baudrate`. Only a
  product whose port is not fixed by its board adds `port` and `direction`.

## A start, step by step

1. `submit(Start)` refuses at once what is already known to be useless, with its reason
   (`StartBlocker`); the furnace would only say "busy".
2. The speed of rise and the power limit are read again: they are set at the furnace, and go back
   unchanged with the new set-point and the request, in one message. All is accepted, or nothing.
3. `CommandResult::Done` means "the request is on the panel of the furnace". **Nothing heats yet.**
   `status.request` tells the rest: waiting, accepted, refused, too late, cancelled.

## Rules

| Rule | Reason |
|---|---|
| The furnace is read every second | it stops a heating started from the bus after 60 s of silence |
| No measurement for 5 s: link lost, every value disappears | an old temperature looks like a new one |
| A start is sent once, even without answer | it may have arrived, and its person may have refused |
| A start or a set-point without answer is dropped after 5 s, or with the link | it must not leave by surprise, much later |
| A stop replaces any other command and is tried for 60 s | stopping is never the dangerous choice; after 60 s the furnace has stopped by itself |
| Nothing but the clock is written after a connection | a cable that comes back must not change anything |
| Another version of the table: nothing shown, nothing sent | its registers may mean something else |
| A fault or a lost link is "out of specification" on the panel | the measurement is right, but nobody knows whether the gas was converted |

A program that ends does **not** stop the furnace: a restart within 60 s goes on, otherwise the
furnace stops by itself.

The set-point of the furnace is not an interlock: no crate here links the validity of a measurement to
the temperature of the furnace. That is a decision for each product.

## Tests

* `tests/real_furnace.rs` compares every byte with a conversation recorded on the **real program** of
  the furnace, run on its simulated board, and checks that `simulation` answers the same.
* `tests/client.rs` plays the whole story, the refusals and every loss of message with an artificial
  clock.
* `tests/service.rs` runs the thread, in real time.

**Never tried on a real bus**: the timing of a real port and of its transceiver is only calculated.
