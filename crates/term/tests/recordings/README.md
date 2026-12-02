# Replay recordings

Raw program output, replayed through the emulator by `tests/replay.rs`.
Each `NAME.bin` is fed into a terminal of the size encoded in its file name
(`NAME.COLSxROWS.bin`), and the resulting screen is compared with the
snapshot in `snapshots/`.

Record new ones with the `record` example (see its documentation). Do not
record anything that shows private paths, account information or tokens.
