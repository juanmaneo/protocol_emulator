# One fresh detached process per public repair_timing regression case.
if {[llength $argv] != 3} {
    error "usage: launch-fixture.tcl /nix/store/<diagnostic-tool> case unique-result-name"
}
lassign $argv tool mode output
if {![regexp {^/nix/store/[a-z0-9]+-openroad-(hold-fence|negotiation)-diagnostic-26Q4$} $tool] ||
    $mode ni {exclusive absent inclusive multibox outside} ||
    ![regexp {^[a-z0-9-]+$} $output]} {
    error "unsafe diagnostic tool, case, or result path"
}
set root [file normalize [file join [file dirname [info script]] ../../../..]]
set experiment $root/target/physical-audit/helper-rootcause-m-s
set result $experiment/$output
set owned $experiment/owned-v4
if {[string match *-hold-fence-diagnostic-* $tool]} {
    set tool_host $experiment/nix-build/store/[file tail $tool]
} else {
    set tool_host $root/target/physical-audit/legalizer-build-m-q$tool
}
if {![file isdirectory $result] || ![file isfile $owned/check-hold-origin.tcl] ||
    ![file isfile $tool_host/bin/openroad]} {
    error "missing result directory, frozen fixture, or diagnostic binary"
}
set command "exec > /result/tool.log 2>&1; $tool/bin/openroad -version; exec $tool/bin/openroad -exit -threads 2 -no_splash /experiment/fixture-entry.tcl"
set launch [list docker run -d --name physical-hold-$output \
    --network none --cpus 2 --memory 4g --memory-swap 4g --pids-limit 256 \
    --user 1001:1002 --env HOLD_ORIGIN_CASE=$mode --env RSZ_TEST_ROOT=/regression \
    --mount type=bind,source=$tool_host,target=$tool,readonly \
    --mount type=bind,source=$root/target/physical-audit/helper-insertion-m-r/source/OpenROAD/src/rsz/test,target=/regression,readonly \
    --mount type=bind,source=$owned,target=/owned,readonly \
    --mount type=bind,source=$experiment,target=/experiment,readonly \
    --mount type=bind,source=$result,target=/result \
    --workdir /result --env OMP_NUM_THREADS=2 --env OPENBLAS_NUM_THREADS=2 \
    --entrypoint /bin/sh \
    sha256:c575cd541f3b19f736adb2002f0ebd71e40d7655d2ecb0ca21f8975b6dad90e3 -c $command]
set channel [open $result/launch.tcl-list {WRONLY CREAT EXCL}]
puts $channel $launch
close $channel
set identifier [exec {*}$launch]
set channel [open $result/container-id.txt {WRONLY CREAT EXCL}]
puts $channel $identifier
close $channel
puts $identifier
