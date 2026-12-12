# Running LibreLane

Install the IHP PDK at `target/pdk/ihp-sg13cmos5l` and make sure Docker is running.
Use `CONTAINER_ENGINE` to select another container engine or `LIBRELANE_IMAGE`
to override the default image.

```sh
cargo xtask librelane br_efpga my-efpga-run --to OpenROAD.DetailedPlacement
```

Choose a JSON config from this directory and a new run tag. Add `--dry-run`
before the config name to preview the command. Logs and results are saved in
`target/librelane/runs/<tag>/`.

Check the power-grid report before continuing to routing; stop if it reports
violations.
