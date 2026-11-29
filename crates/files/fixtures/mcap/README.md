# A recording made by Disrupt's own recorder

`recorder.mcap` was written on 2026-11-29 by `crates/recorder` as it stood at commit
4638ed7, through its public API, with a stand-in machine connected (as
`crates/recorder/tests/recording.rs` does): 200 samples of `motor1/position`
(`sin(0.05 i)`) and 100 of `motor1/current`, 10 ms apart; one warning in the machine's log
(`motor1 is hot`); and a frame system with one camera, then the machine disconnected. It is
zstd-compressed JSON, as every recording the app makes.

The program that made it depends on `disrupt-recorder`, which builds the machine
connection, so it is kept out of this crate's dependencies. To make another, put this in
a project of its own with path dependencies on `crates/agent`, `crates/engine`,
`crates/machine` and `crates/recorder`, and run it under `scripts/agents/slot.sh heavy`:
it starts `Recordings` on a temporary folder, connects a stand-in `Machine`, appends the
samples to the engine, pushes the log entry, disconnects, and copies the one recording
listed to the path given.
