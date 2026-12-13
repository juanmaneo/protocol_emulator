# etpu

Software model of the eTPU, the brick's matrix unit. It is a 2 × 2 INT8 weight-stationary
multiply-accumulate array with 32-bit accumulators by default, a ReLU on the output and a small
sequencer.

The model is the reference for `systemverilog/rtl/etpu.sv`. The two agree cycle for cycle on the
traces in `tests/vectors/`. The RTL registers the operation port on entry, so each operation takes
effect one clock after it is presented.

## Run the tests

```sh
cargo test -p etpu
```

`hw_marlin` runs the same traces against the RTL.
