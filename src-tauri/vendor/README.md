# vendored library copies

## vendor/ts-bookkeeping

A copy of `utils/ts-bookkeeping` from https://github.com/ReSpeak/tsclientlib (commit ee3bc6f), with these changes:

1. `build/message_parser.rs`: timestamps larger than 100,000,000,000 are read as milliseconds instead of seconds.
   Without this, any server that stamps chat messages in milliseconds made the library reject every incoming
   message with "Cannot parse ... as DateTimeOffset".
2. `Cargo.toml`: dependencies point at the same git commit instead of relative paths, and the benchmarks are removed.

3. `build/MessageDeclarations.tt`: `ClientPoke` is accepted whether the server sends it as a normal or a
   low-priority command. The library only accepted the low-priority form, so pokes from servers using the
   normal form were dropped as malformed.

The code is MIT OR Apache-2.0, like the original.

## vendor/tsclientlib

A copy of `tsclientlib` from the same commit, with its dependencies pointed at git instead of relative paths, and one change:

- `src/lib.rs`: when the server answers a file transfer with the address `0.0.0.0`, connect to the server's own
  address instead. Without this, every avatar and icon download failed with "address not valid".
- `src/lib.rs`: the raw `notifyclientleftview` message is also handed to the application. The book event for a
  client leaving only carries the reason code, so the kick/ban message and the ban length were lost. Quorum's
  server history uses them.
