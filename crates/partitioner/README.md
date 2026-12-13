# partitioner

Places software on the 32-bit grid described in `docs/architecture.md`. You give it a task graph
and it:

- assigns every task to a site,
- routes each edge over the links between sites,
- reports the traffic and any rule the placement breaks.

A task is an assembled program for a tiny CPU, a buffer of bridge SRAM or a kernel for an eTPU.
An edge gives the bits per cycle that move between two tasks.

## Graph file

One directive per line. Text after `#` is a comment, and a program's path is relative to the graph
file. An edge can only name tasks defined above it.

```text
program uart examples/uart_tx.asm
buffer frame 64
kernel mac 16
edge uart frame 8
```

## Run

```sh
cargo run -q -p partitioner -- <graph> [out-dir]
```

The output directory defaults to `target/partitioner`. It receives:

- `placement.txt`, `routes.txt` and `cost.txt`,
- one `cpu<N>.hex` for each tiny CPU that has a program.

The exit status is 1 when the placement breaks a rule. The files are still written, so you can read
the violations.

## Run the tests

```sh
cargo test -p partitioner
```
