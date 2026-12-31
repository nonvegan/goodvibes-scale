# Protocol

What the Rowenta type 1019 scale sends, a "classic" dialect of the QN/Yolanda protocol. Values below are made up.

It advertises as `SEB-Scale` while someone is on it, and for a short while after. No pairing.

| Service | Notifies | Write to |
|---|---|---|
| `FFF0` | `FFF1` | `FFF2` |
| `FFE0` | `FFE1` | `FFE3`, and `FFE4` for the clock |

The scale answered on `FFF0` when this was worked out. `FFE0` is what other scales of the family use.

## Frames

Byte 0 is the kind, byte 2 the protocol type (`15` here) and the last byte the sum of all others. Byte 1 is meant
to be the length, but the `12` frame says 15 and is 18 long, so go by the sum only.

| From | Kind | Meaning |
|---|---|---|
| scale | `12` | Hello, with the scale's address in bytes 3 to 8. Odd byte 10: weights are in 1/100 kg, otherwise 1/10 |
| app | `13 09 15 01 10 00 00 00 42` | Settings, in kg |
| app | `02` + 4 bytes | Clock: seconds since 2000-01-01 UTC, little-endian. This one has no sum |
| scale | `14` | Settings accepted |
| app | `20 08 15` + clock + sum | Clock again |
| scale | `21` | Can be ignored |
| scale | `10` | Weight, below |

### Weight, `10`

`10 0b 15 1c 48 01 02 1c 01 f0 00` + sum is 72.40 kg, final, 540 and 496 ohm.

| Bytes | Meaning |
|---|---|
| 3, 4 | Weight, big-endian |
| 5 | `01` when final |
| 6, 7 | First resistance in ohm, big-endian. 0 when not measured |
| 8, 9 | Second resistance |

The final frame is repeated, and a reconnect soon after sends the weight again without resistances.

### Stored weigh-ins, `22` and `23`

Not confirmed on this scale. The app asks with `22 06 <type> 00 03` + sum, and similar scales answer with one `23`
frame each: count in byte 3, index in 4, clock in 5 to 8 (little-endian), weight in 9 and 10, resistances in 11 to 14
(big-endian). Reading them may delete them from the scale, so the app saves the raw answer first.
