# The protocol, version 1

What a program has to do to send a picture to luneo-beam. `crates/proto` is the reference: a Rust library without `std` and
without allocation, used by the receiver. Its first sender was a part of [luneo](https://github.com/tangowerk/luneo) until the end of 2026.
`crates/proto/examples/send.rs` is a small sender to start from.

UDP to port 24198, little endian, at most 1472 bytes a packet. There is no pairing and no encryption: use it in a network you trust.

## Every packet

| Bytes | |
|---|---|
| 0-1 | `LB` |
| 2 | version of the protocol: 1 |
| 3 | type |
| 4-7 | session: a number the sender chooses and keeps |

| Type | | From | |
|---|---|---|---|
| 0 | Hello | receiver | the answer to a sender of another version; nothing else in it |
| 1 | Lines | sender | a fragment of a block of lines |
| 2 | Vsync | receiver | at every vertical sync: time, picture shown, mode, sound, remote |
| 3 | SetMode | sender | the mode the display should have |
| 4 | Audio | sender | 16 bit stereo samples at 48 kHz |
| 5 | Desk | sender | names of the scenes, shape of the picture, locked or not |

The layouts are in `crates/proto/src/packet.rs`, the modes in `mode.rs`.

## How it goes

1. The sender repeats **SetMode** (every 300 ms will do) until the reports name exactly this mode. The first sender has the display until it has been
   silent for a second; then the next one may have it.
2. The receiver answers with a **Vsync** report at every vertical sync. That is the clock to draw by: `Pacer` tells when to begin a picture
   so that it is there just in time.
3. A picture goes out as blocks of lines, each raw or one LZ4 block, cut into **Lines** fragments. A lost packet costs its block, not the picture; the
   report says how many lines were missing.
4. **Audio** is played by the receiver's clock. The report says how far it is; the sender keeps its lead over that.

The receiver refuses signals that could harm a TV set (`Scart::is_safe`).

It has one output, for a CRT or over HDMI, and only the modes of that one. A **SetMode** for the other one gets a report that names the mode there is, as always, and that never becomes the one asked for.
Such a sender doesn't get the display: the screen stays as it is, and the receiver tells its user why. A sender that hears another mode for longer than a second or two should tell its user the same: over
SCART modes are for a CRT, the others for HDMI.

## Versions

- Sender and receiver must have the **same version**. It has nothing to do with the version of the crate or of a release.
- The eight bytes at the beginning and Hello are the same in every version, for good. A receiver that gets another version answers with a Hello of its
  own version (at most twice a second, and only while nobody has the display) and says on the TV set which side needs the update: the one with the lower number.
  A sender that gets a packet of another version should tell its user the same.
- **No new version** for: a new packet type (unknown ones are ignored), new fields at the end of a packet (a reader takes what it knows, and does
  without what isn't there), a use for bits and bytes that were zero, if zero goes on meaning what it did.
- **A new version** for everything else. It comes with a release that says so, and with a tag `proto-vN.x.y` of the library that senders can pin.
