# SPDX-License-Identifier: Apache-2.0
# Static raw-origin guard tests, not real placement evidence.
source [file join [file dirname [info script]] physical.tcl]
namespace eval displacement_fixture {
    variable x 1000
    variable y 2000
    variable cells {::displacement_fixture::cell}
    variable name cell0
    proc block {method} {
        variable cells
        switch -- $method {
            getInsts { return $cells }
            getDbUnitsPerMicron { return 1000 }
            default { error "unexpected block method $method" }
        }
    }
    proc cell {method} {
        variable x
        variable y
        variable name
        switch -- $method {
            getName { return $name }
            getLocation { return [list $x $y] }
            default { error "unexpected cell method $method" }
        }
    }
}
namespace eval ord {
    proc get_db_block {} { return ::displacement_fixture::block }
}
proc rejects {script pattern} {
    set code [catch {uplevel 1 $script} message]
    if {$code != 1 || ![string match "*$pattern*" $message]} {
        error "FAIL: expected $pattern, got $message"
    }
}
set origins [physical::locations]
physical::audit_unchanged $origins
set ::displacement_fixture::x 1001
rejects {physical::audit_unchanged $origins} "moved or replaced"
set ::displacement_fixture::x 501000
set ::displacement_fixture::y 102000
physical::audit_displacement $origins 500 100
set ::displacement_fixture::x 501001
rejects {physical::audit_displacement $origins 500 100} "original-input displacement exceeded"
set ::displacement_fixture::x -499001
rejects {physical::audit_displacement $origins 500 100} "original-input displacement exceeded"
set ::displacement_fixture::x 1000
set ::displacement_fixture::y -98001
rejects {physical::audit_displacement $origins 500 100} "original-input displacement exceeded"
set ::displacement_fixture::y 2000
foreach limit {0 -1 NaN Inf invalid} {
    rejects {physical::audit_displacement $origins $limit 100} "invalid displacement limit"
    rejects {physical::audit_displacement $origins 500 $limit} "invalid displacement limit"
}
set ::displacement_fixture::cells {}
rejects {physical::audit_unchanged $origins} "changed the instance inventory"
rejects {physical::audit_displacement $origins 500 100} "changed the instance inventory"
set ::displacement_fixture::cells {::displacement_fixture::cell}
set ::displacement_fixture::name replacement
rejects {physical::audit_unchanged $origins} "moved or replaced"
rejects {physical::audit_displacement $origins 500 100} "new legalization instance"
puts PASS
