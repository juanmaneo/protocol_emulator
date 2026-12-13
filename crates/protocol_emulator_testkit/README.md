# protocol_emulator_testkit

Helpers shared by the integration tests of `protocol_emulator`. It is a library with no binary.

It provides:

- loading the examples in `examples/` (assembled source or `.hex` listing),
- running the CPU in closed loop with a peer on the pins,
- decoding UART frames and checking their bit period,
- checking pin traces (driven pins, repeats),
- modelling the open-drain I2C and I3C bus.

The integration tests live in `crates/protocol_emulator/tests/` because they run the
`protocol_emulator` binary, which only that package's tests can reach.

## Run the tests

```sh
cargo test -p protocol_emulator
```
