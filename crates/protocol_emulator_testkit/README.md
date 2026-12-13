# protocol_emulator_testkit

Test support and integration tests for the `protocol_emulator` crate. The library holds helpers
shared by the tests: loading programs, running the CPU in closed loop, decoding 8N1 serial, and
checking traces. The `tests/` directory holds the integration tests for the CPU, the brick, the
examples and the protocols.

The crate also builds `protocol_emulator_test_cli`, a second binary built from the `protocol_emulator`
command-line source.

The tests do not compile yet, so `cargo test -p protocol_emulator_testkit` does not pass.

## Run the tests

```sh
cargo test -p protocol_emulator_testkit
```
