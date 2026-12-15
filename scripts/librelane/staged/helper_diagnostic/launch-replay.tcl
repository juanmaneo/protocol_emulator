# Launch a retained diagnostic binary; never resolves an image tag or live RTL.
if {[llength $argv] != 2} {error "usage: launch-replay.tcl /nix/store/...-openroad-hold-fence-diagnostic-26Q4 unique-result-name"}
lassign $argv tool output
if {![regexp {^/nix/store/[a-z0-9]+-openroad-hold-fence-diagnostic-26Q4$} $tool] ||
    ![regexp {^[a-z0-9-]+$} $output]} {error "unsafe diagnostic tool or result path"}
set root [file normalize [file join [file dirname [info script]] ../../../..]]
set experiment $root/target/physical-audit/helper-rootcause-m-s
set result $experiment/$output
set owned $experiment/owned-v4
set tool_host $experiment/nix-build/store/[file tail $tool]
if {![file isdirectory $result] || ![file isfile $owned/replay.tcl] ||
    ![file isfile $tool_host/bin/openroad]} {error "missing frozen scripts, binary, or result directory"}
set command "exec > /result/tool.log 2>&1; $tool/bin/openroad -version; exec $tool/bin/openroad -exit -threads 4 -no_splash -metrics /result/metrics.json /owned/replay.tcl"
set launch [list docker run -d --name physical-hold-origin-$output \
    --network none --cpus 4 --memory 8g --memory-swap 8g --pids-limit 512 \
    --user 1001:1002 \
    --mount type=bind,source=$root/target/physical-audit/rebalance-m/snapshot,target=$root,readonly \
    --mount type=bind,source=$root/target/physical-brick-rebalance-20261214/middle/runs,target=$root/target/physical-brick-rebalance-20261214/middle/runs,readonly \
    --mount type=bind,source=$root/target/physical-audit/legalize-m-n,target=/audit,readonly \
    --mount type=bind,source=$root/target/physical-audit/legalizer-build-m-q,target=/diagnostic,readonly \
    --mount type=bind,source=$tool_host,target=$tool,readonly \
    --mount type=bind,source=$root/target/physical-audit/helper-insertion-m-r,target=/experiment,readonly \
    --mount type=bind,source=$owned,target=/owned,readonly \
    --mount type=bind,source=$result,target=/result \
    --workdir $root --env OMP_NUM_THREADS=4 --env OPENBLAS_NUM_THREADS=4 \
    --env MAX_CORES=4 --env _OPENLANE_MAX_CORES=4 --entrypoint /bin/sh \
    sha256:c575cd541f3b19f736adb2002f0ebd71e40d7655d2ecb0ca21f8975b6dad90e3 -c $command]
set channel [open $result/launch.tcl-list {WRONLY CREAT EXCL}]
puts $channel $launch
close $channel
set identifier [exec {*}$launch]
set channel [open $result/container-id.txt {WRONLY CREAT EXCL}]
puts $channel $identifier
close $channel
puts $identifier
