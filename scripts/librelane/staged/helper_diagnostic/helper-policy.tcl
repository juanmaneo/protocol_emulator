# Target-only policy: never change a cell location or a frozen helper's owner.
namespace eval helper_policy {
    variable accepted {}
    variable library_cache {}

    proc read_value {path} {
        set channel [open $path r]
        set value [string trim [read $channel]]
        close $channel
        return $value
    }

    proc liberty {master} {
        variable library_cache
        if {[dict exists $library_cache $master]} {return [dict get $library_cache $master]}
        set cells [get_lib_cells -quiet */$master]
        if {[llength $cells] != 3} {error "expected three Liberty views: $master"}
        set evidence {}
        foreach cell $cells {
            set ports {}
            set iterator [$cell liberty_port_iterator]
            while {[$iterator has_next]} {
                set port [$iterator next]
                lappend ports [list [get_property $port name] [get_property $port direction] \
                    [$port function] [$port tristate_enable]]
            }
            $iterator finish
            if {![get_property $cell is_buffer] || [get_property $cell is_inverter] ||
                [lsort $ports] ne {{A input {} {}} {X output A {}}}} {
                error "not an electrically transparent A/X buffer: $master"
            }
            lappend evidence [list cell [get_property $cell full_name] \
                file [get_property $cell filename] ports [lsort $ports]]
        }
        dict set library_cache $master $evidence
        return $evidence
    }

    # Both sides of each visited net are inventoried. Traversal crosses only
    # electrically verified helpers, terminating at hierarchy-owned real logic.
    proc walk {net direction block topology owners visiting proof_name} {
        upvar 1 $proof_name proof
        set key [list [$net getName] $direction]
        if {$key in $visiting} {error "helper graph cycle: $key"}
        if {[dict exists $proof visited $key]} {return}
        lappend visiting $key
        lassign [physical::net_endpoints $net] drivers sinks
        dict set proof nets [$net getName] [list type [$net getSigType] drivers $drivers sinks $sinks]
        set endpoints [expr {$direction eq "source" ? $drivers : $sinks}]
        if {![llength $endpoints]} {error "unconnected real $direction: [$net getName]"}
        foreach endpoint $endpoints {
            lassign $endpoint type name
            if {$type eq "port"} {
                dict lappend proof endpoints [list $direction port $name shared]
                continue
            }
            if {![dict exists $topology kinds $name]} {
                dict lappend proof endpoints [list $direction cell $name [dict get $owners $name]]
                continue
            }
            set kind [dict get $topology kinds $name]
            if {$kind eq "load"} {error "unexpected dummy load on ordinary signal branch: $name"}
            set inst [$block findInst $name]
            set master [[$inst getMaster] getName]
            dict set proof liberty $master [liberty $master]
            lassign [dict get $topology links $name] input output
            set next [expr {$direction eq "source" ? $input : $output}]
            if {[$next getSigType] ne [$net getSigType]} {error "helper changes net type: $name"}
            walk $next $direction $block $topology $owners $visiting proof
        }
        dict set proof visited $key 1
    }

    proc analyze {plan block frozen} {
        set assignment [::physical::original_db_assignment $plan $block]
        set owners [dict get $assignment owners]
        set topology [physical::db_topology $block]
        set proofs {}
        set memo {}
        dict for {name kind} [dict get $topology kinds] {
            if {$kind ne "buffer" || [dict exists $frozen $name] || [physical::owner $plan $name] ne {}} {continue}
            set inst [$block findInst $name]
            set master [[$inst getMaster] getName]
            lassign [dict get $topology links $name] input output
            set proof [dict create new_since_accepted_cts 1 origin [$inst getLocation] \
                original_group [$inst getGroup] master $master]
            dict set proof liberty $master [liberty $master]
            set sources [physical::trace_regions $input source $topology $owners {} memo]
            set destinations [physical::trace_regions $output sink $topology $owners {} memo]
            walk $input source $block $topology $owners {} proof
            walk $output sink $block $topology $owners {} proof
            dict set proof source_regions $sources
            dict set proof destination_regions $destinations
            set region shared
            if {[llength $sources] == 1 && $sources eq $destinations && $sources ne {shared}} {
                set region [lindex $sources 0]
                dict set assignment owners $name $region
                dict set assignment movable $name 1
            }
            dict set proof selected_region $region
            dict set proofs $name $proof
        }
        dict set assignment ordinary_proofs $proofs
        return $assignment
    }

    proc install {frozen} {
        variable accepted
        if {[llength [info commands ::physical::original_db_assignment]]} {error "policy already installed"}
        if {![dict size $frozen]} {error "missing accepted CTS inventory"}
        set accepted $frozen
        rename ::physical::db_assignment ::physical::original_db_assignment
        proc ::physical::db_assignment {plan block} {
            return [::helper_policy::analyze $plan $block $::helper_policy::accepted]
        }
    }
}
