# librelane_bot

Runs LibreLane, the physical design flow, in its pinned container image. It checks the arguments,
links the run directory into `target/librelane` and starts the container with the design and PDK
mounted.

It is used by `cargo xtask librelane`. Add `--dry-run` to print the container command and run
directory without starting anything:

```sh
cargo xtask librelane --dry-run <config-name> <run-tag>
```

The container engine comes from `CONTAINER_ENGINE` and defaults to `docker`. Set it to `podman`
to use Podman.

## Run the tests

```sh
cargo test -p librelane_bot
```

The tests do not start a container.
