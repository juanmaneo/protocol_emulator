#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Stdlib tests with opt-in tiny OpenROAD and LibreLane/Yosys fixtures.

python3 -m unittest discover -s scripts/librelane/staged -p test_configure.py -v
STAGED_OPENROAD_IMAGE=ghcr.io/librelane/librelane:3.1.0.dev8 python3 -m unittest discover -s scripts/librelane/staged -p test_configure.py -v

The OpenROAD tests create tiny leaf-cell DBs, initialize actual PDK rows, apply
our Tcl, and inspect the resulting real FENCE/group/SRAM objects. They test the
hook, not timing/placement closure or actual staged synthesized hierarchy.
The hierarchy regression maps only three tiny parameterized lanes; it never
synthesizes the CPU or runs placement. STAGED_LIBRELANE_IMAGE can enable that
regression alone; STAGED_OPENROAD_IMAGE enables both container test groups.
STAGED_BRIDGE_FLOORPLAN_STATE can additionally point to a saved bridge
floorplan state_in.json to replay floorplan through PDN without synthesis.
STAGED_BRIDGE_REPLAY_TO_PLACEMENT=1 extends that replay through placement.
STAGED_BRIDGE_REPAIR_STATE replays just saved post-GPL repair and placement.
"""

import hashlib
import importlib.util
import json
import os
import re
import subprocess
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
SPEC = importlib.util.spec_from_file_location(
    "staged_configure", HERE / "configure.py"
)
configure = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(configure)


class GeometryTests(unittest.TestCase):
    def setUp(self):
        self.plan = configure.load_plan()

    def test_masks_and_all_stage_nonoverlap(self):
        for stage, masks, count in (
            ("cpu", (0, 0), 1),
            ("bridge", (4, 0), 2),
            ("etpu", (4, 2), 3),
            ("full", (15, 15), 9),
        ):
            with self.subTest(stage=stage):
                regions = configure.stage_regions(self.plan, stage)
                self.assertEqual(len(regions), count)
                self.assertEqual(
                    tuple(self.plan["stages"][stage].values()), masks
                )
                self.assertEqual(
                    regions["cpu"]["rect"], [462.08, 130.32, 1262.08, 580.32]
                )

    def test_unknown_stage(self):
        with self.assertRaisesRegex(ValueError, "unknown stage"):
            configure.stage_regions(self.plan, "../../unsafe")

    def test_out_of_bounds_and_zero_area(self):
        for rect in ([0, 0, 1800, 100], [0, 0, 0, 5], [0, 0, float("nan"), 8]):
            with self.subTest(rect=rect):
                self.plan["regions"]["cpu"]["rect"] = rect
                with self.assertRaises(ValueError):
                    configure.stage_regions(self.plan, "cpu")

    def test_overlap_rejected_in_full_even_when_incremental_is_legal(self):
        self.plan["regions"]["bridge_w"]["full_rect"] = self.plan["regions"][
            "cpu"
        ]["rect"]
        configure.stage_regions(self.plan, "bridge")
        with self.assertRaisesRegex(ValueError, "overlapping"):
            configure.stage_regions(self.plan, "full")

    def test_rotation_of_logical_region_rejected(self):
        self.plan["regions"]["cpu"]["orientation"] = "E"
        with self.assertRaisesRegex(ValueError, "cannot be rotated"):
            configure.stage_regions(self.plan, "cpu")

    def test_missing_mask_region_rejected(self):
        del self.plan["regions"]["etpu_ne"]
        with self.assertRaisesRegex(ValueError, "count"):
            configure.stage_regions(self.plan, "full")

    def test_fixed_die_clock_schema_parameters_and_sources(self):
        for stage in configure.STAGES:
            cfg, regions = configure.make_config(
                root=configure.ROOT,
                pdk_root=configure.ROOT / "target/pdk",
                stage=stage,
                plan=self.plan,
            )
            self.assertEqual(cfg["DIE_AREA"], [0, 0, 1724.16, 710.64])
            self.assertEqual(cfg["CLOCK_PERIOD"], 10.4)
            self.assertIsInstance(cfg["SYNTH_PARAMETERS"], list)
            self.assertEqual(cfg["SYNTH_HIERARCHY_MODE"], "deferred_flatten")
            self.assertTrue(cfg.get("ERROR_ON_UNMAPPED_CELLS", True))
            self.assertEqual(Path(cfg["PNR_SDC_FILE"]), HERE / "staged.sdc")
            self.assertEqual(cfg["SIGNOFF_SDC_FILE"], cfg["PNR_SDC_FILE"])
            if stage == "full":
                self.assertEqual(cfg["PDN_HPITCH"], 20)
                self.assertIn("UNVALIDATED", self.plan["status"])
            else:
                self.assertNotIn("PDN_HPITCH", cfg)
            self.assertIn(
                "pe_nibble.sv", [Path(p).name for p in cfg["VERILOG_FILES"]]
            )
            self.assertIn(
                "br_stage.sv", [Path(p).name for p in cfg["VERILOG_FILES"]]
            )
            self.assertTrue(
                all(Path(p).is_absolute() for p in cfg["VERILOG_FILES"])
            )
            self.assertTrue(cfg["RUN_LINTER"])
            self.assertTrue(cfg["RUN_MAGIC_DRC"])
            self.assertTrue(cfg["RUN_KLAYOUT_DRC"])
            self.assertEqual(
                set(cfg.get("MACROS", {})),
                set() if stage == "cpu" else {configure.SRAM},
            )

    def test_pdn_macro_patterns_match_only_staged_sram_instances(self):
        config, _ = configure.make_config(
            root=configure.ROOT,
            pdk_root=configure.ROOT / "target/pdk",
            stage="bridge",
            plan=self.plan,
        )
        for connection in config["PDN_MACRO_CONNECTIONS"]:
            pattern, power, ground, power_pin, ground_pin = connection.split()
            self.assertEqual(
                (power, ground, ground_pin), ("VPWR", "VGND", "VSS!")
            )
            self.assertIn(power_pin, ("VDD!", "VDDARRAY!"))
            for bit in range(4):
                for name in (
                    f"fabric.g_bridge[{bit}].g_present.bridge.sram.u_macro",
                    f"fabric/g_bridge[{bit}]/g_present/bridge/sram/u_macro",
                    f"fabric/g_bridge[{bit}].g_present.bridge/sram/u_macro",
                ):
                    for spelling in (
                        name,
                        name.replace("[", r"\[").replace("]", r"\]"),
                    ):
                        with self.subTest(pattern=pattern, name=spelling):
                            self.assertIsNotNone(
                                re.fullmatch(pattern, spelling)
                            )
            for name in (
                "fabricXg_bridge[2].g_present.bridge.sram.u_macro",
                "fabric.g_bridge2.g_present.bridge.sram.u_macro",
                "fabric.g_bridge[4].g_present.bridge.sram.u_macro",
                "fabric.g_bridge[2].g_absent.bridge.sram.u_macro",
                "fabric.g_bridge[2].g_present.bridge.arbiter.u_macro",
                "fabric.g_bridge[2].g_present.bridge.sramX.u_macro",
                "fabric.g_bridge[2].g_present.bridge.sram.u_macro_extra",
                "other.fabric.g_bridge[2].g_present.bridge.sram.u_macro",
            ):
                with self.subTest(pattern=pattern, name=name):
                    self.assertIsNone(re.fullmatch(pattern, name))

    def test_tcl_literal_brackets_preserved_and_injection_refused(self):
        data = configure.region_data(
            self.plan, "bridge", configure.stage_regions(self.plan, "bridge")
        )
        self.assertIn("{fabric/g_bridge[2].g_present.bridge}", data)
        with self.assertRaises(ValueError):
            configure.tcl_atom("bad}\nexec evil")


class GenerationTests(unittest.TestCase):
    def setUp(self):
        # Build only tiny fake input files, not a PDK or production RTL copy.
        parent = configure.ROOT / "target/tmp"
        parent.mkdir(parents=True, exist_ok=True)
        self.temp = tempfile.TemporaryDirectory(
            prefix="staged-config-test-", dir=parent
        )
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        plan = configure.load_plan()
        cfg, _ = configure.make_config(
            root=self.root,
            pdk_root=self.root / "target/pdk",
            stage="bridge",
            plan=plan,
        )
        self.config = cfg
        self.pdk = self.root / "target/pdk" / plan["pdk"]
        self.pdk_inputs = [
            self.pdk / name
            for name in (
                "libs.ref/sg13cmos5l_stdcell/lef/sg13cmos5l_tech.lef",
                "libs.ref/sg13cmos5l_stdcell/lef/sg13cmos5l_stdcell.lef",
                "libs.ref/sg13cmos5l_stdcell/lib/typ.lib",
                "libs.ref/sg13cmos5l_stdcell/gds/sg13cmos5l_stdcell.gds",
                "libs.ref/sg13cmos5l_stdcell/verilog/sg13cmos5l_stdcell.v",
                "libs.ref/sg13cmos5l_io/lef/sg13cmos5l_io.lef",
                "libs.tech/librelane/config.tcl",
                "libs.tech/librelane/sg13cmos5l_stdcell/config.tcl",
                "libs.tech/librelane/sg13cmos5l_stdcell/tracks.info",
                "libs.tech/librelane/sg13cmos5l_stdcell/latch_map.v",
                "libs.tech/librelane/sg13cmos5l_stdcell/synth_exclude.cells",
                "libs.tech/librelane/IHP_rcx_patterns.rules",
                "libs.tech/openroad/rc.tcl",
                "libs.tech/klayout/tech/drc/rule_decks/density.drc",
                "libs.tech/klayout/tech/sg13cmos5l.lyt",
                "libs.tech/magic/ihp-sg13cmos5l.tech",
                "libs.tech/netgen/ihp-sg13cmos5l_setup.tcl",
                "libs.tech/parasitics/rc.tcl",
            )
        ]
        paths = configure.configured_input_files(cfg) + self.pdk_inputs
        paths.append(self.root / "scripts/librelane/staged/floorplan.tcl")
        for path in paths:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("// fixture\n")

    def test_reproducible_absolute_and_isolated(self):
        first = configure.generate("bridge", root=self.root)
        contents = first.read_bytes()
        self.assertEqual(
            first, self.root / "target/brick-stages/bridge/config.json"
        )
        self.assertEqual(
            configure.generate("bridge", root=self.root).read_bytes(), contents
        )
        manifest = json.loads((first.parent / "manifest.json").read_text())
        self.assertTrue(Path(manifest["pdk_root"]).is_absolute())
        self.assertIn("NOT completed", manifest["status"])
        self.assertIn("StagedClassic", first.read_text())
        sdc = self.root / "scripts/librelane/staged/staged.sdc"
        self.assertIn(str(sdc), manifest["source_sha256"])

    def test_manifest_hashes_configured_macro_and_installed_pdk_inputs(self):
        path = configure.generate("bridge", root=self.root)
        hashes = json.loads((path.parent / "manifest.json").read_text())[
            "source_sha256"
        ]
        expected = {
            p.resolve()
            for p in configure.configured_input_files(self.config)
            + self.pdk_inputs
        }
        self.assertEqual(list(hashes), sorted(hashes))
        self.assertTrue(all(Path(p).is_absolute() for p in hashes))
        for path in expected:
            with self.subTest(path=path):
                self.assertEqual(
                    hashes[str(path)],
                    hashlib.sha256(path.read_bytes()).hexdigest(),
                )

    def test_changed_physical_inputs_refuse_stale_manifest_without_overwrite(
        self,
    ):
        path = configure.generate("bridge", root=self.root)
        manifest = path.parent / "manifest.json"
        before = manifest.read_bytes()
        inputs = (
            configure.configured_input_files(self.config) + self.pdk_inputs
        )
        for physical_input in sorted(set(inputs)):
            with self.subTest(path=physical_input):
                original = physical_input.read_bytes()
                physical_input.write_bytes(original + b"changed\n")
                try:
                    with self.assertRaises(FileExistsError):
                        configure.generate("bridge", root=self.root)
                    self.assertEqual(manifest.read_bytes(), before)
                finally:
                    physical_input.write_bytes(original)

    def test_fingerprints_resolve_unique_files_and_follow_directory_symlinks(
        self,
    ):
        shared = self.root / "shared"
        shared.mkdir()
        leaf = shared / "mapping.v"
        leaf.write_text("// shared input\n")
        stdcell = self.pdk / "libs.ref/sg13cmos5l_stdcell"
        (stdcell / "alias-a").symlink_to(shared, target_is_directory=True)
        (stdcell / "alias-b").symlink_to(shared, target_is_directory=True)
        (shared / "cycle").symlink_to(stdcell, target_is_directory=True)
        blackbox = Path(self.config["MACROS"][configure.SRAM]["vh"][0])
        alias = self.root / "blackbox-alias.v"
        alias.symlink_to(blackbox)
        hashes = configure.source_fingerprints(
            self.config, self.root / "target/pdk", (alias,)
        )
        self.assertIn(str(leaf.resolve()), hashes)
        self.assertIn(str(blackbox.resolve()), hashes)
        self.assertNotIn(str(alias), hashes)
        self.assertFalse(any("alias-a" in p or "alias-b" in p for p in hashes))
        self.assertEqual(list(hashes), sorted(hashes))
        self.assertEqual(
            hashes,
            configure.source_fingerprints(
                self.config, self.root / "target/pdk"
            ),
        )

    def test_fingerprints_exclude_unrelated_tools_and_caches(self):
        before = configure.source_fingerprints(
            self.config, self.root / "target/pdk"
        )
        for name in (
            "libs.tech/ngspice/simulator.bin",
            "libs.tech/xschem/schematic.sch",
            "libs.tech/klayout/__pycache__/cache.pyc",
            "libs.tech/librelane/.git/config",
            "libs.ref/sg13cmos5l_stdcell/.pytest_cache/results",
            "unrelated-tool/output.log",
        ):
            path = self.pdk / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("not a flow input\n")
        self.assertEqual(
            before,
            configure.source_fingerprints(
                self.config, self.root / "target/pdk"
            ),
        )

    def test_missing_maglef_fails_before_output(self):
        Path(self.config["MAGIC_DRC_MAGLEFS"][0]).unlink()
        with self.assertRaisesRegex(ValueError, "missing stage inputs"):
            configure.generate("bridge", root=self.root)
        self.assertFalse((self.root / "target/brick-stages").exists())

    def test_missing_standardcell_library_fails_before_output(self):
        stdcell = self.pdk / "libs.ref/sg13cmos5l_stdcell"
        stdcell.rename(stdcell.with_name("not-installed"))
        with self.assertRaisesRegex(
            ValueError, "missing installed standard-cell library"
        ):
            configure.generate("bridge", root=self.root)
        self.assertFalse((self.root / "target/brick-stages").exists())

    def test_refuses_existing_user_config_without_partial_rewrite(self):
        path = configure.generate("bridge", root=self.root)
        path.write_text('{"user": true}\n')
        before = (path.parent / "regions.tcl").read_bytes()
        with self.assertRaises(FileExistsError):
            configure.generate("bridge", root=self.root)
        self.assertEqual(path.read_text(), '{"user": true}\n')
        self.assertEqual((path.parent / "regions.tcl").read_bytes(), before)

    def test_missing_input_fails_before_output(self):
        (self.root / "systemverilog/rtl/pe_nibble.sv").unlink()
        with self.assertRaisesRegex(ValueError, "missing stage inputs"):
            configure.generate("bridge", root=self.root)
        self.assertFalse((self.root / "target/brick-stages").exists())

    def test_pdk_symlink_resolves(self):
        real = self.root / "target/pdk"
        link = self.root / "pdk-link"
        link.symlink_to(real, target_is_directory=True)
        path = configure.generate("bridge", pdk_root=link, root=self.root)
        manifest = json.loads((path.parent / "manifest.json").read_text())
        self.assertEqual(manifest["pdk_root"], str(real.resolve()))


@unittest.skipUnless(
    os.environ.get("STAGED_LIBRELANE_IMAGE")
    or os.environ.get("STAGED_OPENROAD_IMAGE"),
    "set STAGED_LIBRELANE_IMAGE for the tiny LibreLane/Yosys regression",
)
class HierarchyTests(unittest.TestCase):
    def test_actual_schema_and_deferred_flatten_keeps_fence_prefixes(self):
        # Exercise LibreLane's real synthesis script and unmapped checker on
        # three tiny parameterized lanes, NOT the CPU or staged RTL design.
        root = configure.ROOT
        pdk = Path(os.environ.get("PDK_ROOT", root / "target/pdk")).resolve()
        with tempfile.TemporaryDirectory(
            prefix="staged-hierarchy-test-", dir=root / "target/tmp"
        ) as directory:
            tmp = Path(directory)
            (tmp / "fixture.v").write_text(
                "module lane #(parameter W=8) "
                "(input clk, input [W-1:0] d, output reg [W-1:0] q);\n"
                "always @(posedge clk) q <= ~d;\nendmodule\n"
                "module br_stage #(parameter BRIDGE_MASK=0, ETPU_MASK=0) "
                "(input clk, input [26:0] d, output [26:0] q);\n"
                "lane #(8) cpu(clk, d[7:0], q[7:0]);\n"
                "lane #(9) cache(clk, d[16:8], q[16:8]);\n"
                "lane #(10) fabric(clk, d[26:17], q[26:17]);\n"
                "endmodule\n"
            )
            script = r"""
import json
import sys
from pathlib import Path
from librelane.state import State, DesignFormat
from librelane.steps.yosys import Synthesis
from librelane.steps.checker import YosysUnmappedCells
sys.path.insert(0, sys.argv[1])
import configure
root, pdk, tmp = configure.ROOT, Path(sys.argv[2]), Path(sys.argv[3])
plan = configure.load_plan()
flow_class = configure.staged_flow_class()
for stage in configure.STAGES:
    config, _ = configure.make_config(
        root=root, pdk_root=pdk, stage=stage, plan=plan
    )
    flow = flow_class(config, design_dir=str(tmp), pdk_root=str(pdk))
    assert flow.config['SYNTH_HIERARCHY_MODE'] == 'deferred_flatten'
    assert flow.config['ERROR_ON_UNMAPPED_CELLS'] is True
    assert Path(flow.config['PNR_SDC_FILE']) == configure.HERE / 'staged.sdc'
print('STAGED_SCHEMA_OK all four stages', flush=True)
from librelane.flows import Flow
expected_dpl = {
    'OpenROAD.RepairDesignPostGPL', 'OpenROAD.DetailedPlacement',
    'OpenROAD.CTS', 'OpenROAD.ResizerTimingPostCTS',
    'OpenROAD.RepairDesignPostGRT', 'OpenROAD.ResizerTimingPostGRT',
}
for stage in ('cpu', 'bridge'):
    config, _ = configure.make_config(
        root=root, pdk_root=pdk, stage=stage, plan=plan
    )
    flow = flow_class(config, design_dir=str(tmp), pdk_root=str(pdk))
    wrapped = set()
    for custom, native in zip(flow.Steps, Flow.factory.get('Classic').Steps):
        if native.id in expected_dpl:
            probe = custom(flow.config, State())
            probe.step_dir = str(tmp/(stage+'-probe-'+native.id))
            Path(probe.step_dir).mkdir()
            original = native.get_script_path(probe)
            script_path = probe.get_script_path()
            command = probe.get_command()
            assert Path(command[0]).name == 'openroad', command
            assert Path(original).suffix == '.tcl', original
            if stage == 'cpu':
                assert script_path == original
            else:
                assert script_path != original
                assert 'source {'+original+'}' in Path(script_path).read_text()
            wrapped.add(native.id)
        elif native.id != 'OpenROAD.Floorplan':
            assert custom is native, native.id
        if native.id == 'OpenROAD.CheckMacroInstances':
            probe = custom(flow.config, State())
            command = probe.get_command()
            assert command[0] == 'sta', command
            assert Path(command[-1]).name == 'check_macro_instances.tcl', command
    assert wrapped == expected_dpl, wrapped
print('STAGED_ENGINES_OK six Tcl DPL steps; native macro checker/STA/Python', flush=True)
for mode in ('keep', 'deferred_flatten'):
    config, _ = configure.make_config(
        root=root, pdk_root=pdk, stage='cpu', plan=plan
    )
    config['VERILOG_FILES'] = [str(tmp / 'fixture.v')]
    config['SYNTH_HIERARCHY_MODE'] = mode

    flow = flow_class(config, design_dir=str(tmp), pdk_root=str(pdk))
    state = Synthesis(flow.config, State()).start(step_dir=str(tmp / mode))
    stats = json.loads((tmp / mode / 'reports/stat.json').read_text())['design']
    count = state.metrics['design__instance_unmapped__count']
    if mode == 'keep':
        assert count == 3, (count, stats)
        assert sum(v for k, v in stats['num_cells_by_type'].items()
                   if k.startswith('$paramod')) == 3, stats
        print('STAGED_KEEP_REPRODUCED three paramod instances', flush=True)
    else:
        assert count == 0, (count, stats)
        assert stats['num_submodules'] == 0, stats
        netlist = Path(str(state[DesignFormat.NETLIST]) + '.json')
        cells = json.loads(netlist.read_text())['modules']['br_stage']['cells']
        for prefix in ('cpu.', 'cache.', 'fabric.'):
            assert any(name.startswith(prefix) for name in cells), (prefix, list(cells))
        assert all(not c['type'].startswith('$') for c in cells.values()), cells
        YosysUnmappedCells(flow.config, state).start(step_dir=str(tmp / 'check'))
        print('STAGED_FLATTEN_OK mapped leaves, prefixes, checker', flush=True)
"""
            command = [
                "docker",
                "run",
                "--rm",
                "--user",
                f"{os.getuid()}:{os.getgid()}",
                "--network",
                "none",
                "-v",
                f"{root}:{root}",
            ]
            if not pdk.is_relative_to(root):
                command += ["-v", f"{pdk}:{pdk}:ro"]
            image = (
                os.environ.get("STAGED_LIBRELANE_IMAGE")
                or os.environ["STAGED_OPENROAD_IMAGE"]
            )
            command += [
                "--entrypoint",
                "python3",
                image,
                "-c",
                script,
                str(HERE),
                str(pdk),
                str(tmp),
            ]
            result = subprocess.run(
                command, text=True, capture_output=True, timeout=60
            )
            output = result.stdout + result.stderr
            self.assertEqual(result.returncode, 0, output)
            for marker in (
                "STAGED_SCHEMA_OK",
                "STAGED_ENGINES_OK",
                "STAGED_KEEP_REPRODUCED",
                "STAGED_FLATTEN_OK",
            ):
                self.assertIn(marker, output)

    @unittest.skipUnless(
        os.environ.get("STAGED_BRIDGE_FLOORPLAN_STATE"),
        "set STAGED_BRIDGE_FLOORPLAN_STATE to replay saved bridge floorplan/PDN",
    )
    def test_saved_bridge_floorplan_pdn_preserves_fixed_sram(self):
        root = configure.ROOT
        pdk = Path(os.environ.get("PDK_ROOT", root / "target/pdk")).resolve()
        saved = Path(os.environ["STAGED_BRIDGE_FLOORPLAN_STATE"]).resolve()
        with tempfile.TemporaryDirectory(
            prefix="staged-bridge-pdn-test-", dir=root / "target/tmp"
        ) as directory:
            script = r"""
import json, subprocess, sys
from pathlib import Path
from librelane.state import State, DesignFormat
sys.path.insert(0, sys.argv[1])
import configure
pdk, tmp, saved = map(Path, sys.argv[2:])
plan = configure.load_plan()
config, regions = configure.make_config(
    root=configure.ROOT, pdk_root=pdk, stage='bridge', plan=plan
)
(tmp/'regions.tcl').write_text(configure.region_data(plan, 'bridge', regions))
(tmp/'floorplan-wrapper.tcl').write_text(
    'source $::env(SCRIPTS_DIR)/openroad/floorplan.tcl\nsource {'
    + str(tmp/'regions.tcl') + '}\nsource {'
    + str(configure.HERE/'floorplan.tcl') + '}\nwrite_views\n')
flow = configure.staged_flow_class()(config, design_dir=str(tmp), pdk_root=str(pdk))
state = State.load(json.loads(saved.read_text()))
active = False
placement = None
checked = []
replay_placement = REPLAY_PLACEMENT
stop = 'OpenROAD.DetailedPlacement' if replay_placement else 'OpenROAD.GeneratePDN'
for ordinal, step in enumerate(flow.Steps):
    if step.id == 'Checker.YosysUnmappedCells':
        active = True
    if not active:
        continue
    assert step.id != 'Yosys.Synthesis'
    state = step(flow.config, state).start(step_dir=str(tmp/(str(ordinal)+'-'+step.id)))
    if step.id in ('OpenROAD.Floorplan', 'Odb.ManualMacroPlacement', 'OpenROAD.GeneratePDN', 'OpenROAD.DetailedPlacement'):
        odb_path = str(state[DesignFormat.ODB])
        snapshot = tmp/'sram.json'
        check = '''import json, odb
from pathlib import Path
db = odb.dbDatabase.create()
odb.read_db(db, ODB_PATH)
b = db.getChip().getBlock()
macros = [i for i in b.getInsts() if i.getMaster().isBlock()]
assert len(macros) == 1
inst = macros[0]
assert inst.getName().replace(chr(92), '') == 'fabric.g_bridge[2].g_present.bridge.sram.u_macro'
assert inst.getPlacementStatus() == 'FIRM', inst.getPlacementStatus()
u = b.getDbUnitsPerMicron(); r = inst.getBBox()
assert 50*u <= r.xMin() < r.xMax() <= 340*u
assert 154*u <= r.yMin() < r.yMax() <= 555.4*u
for pin, net in (('VDD!', 'VPWR'), ('VDDARRAY!', 'VPWR'), ('VSS!', 'VGND')):
    iterm = inst.findITerm(pin)
    assert iterm and iterm.getNet() and iterm.getNet().getName() == net, pin
Path(SNAPSHOT).write_text(json.dumps([list(inst.getLocation()), inst.getOrient()]))
'''.replace('ODB_PATH', repr(odb_path)).replace('SNAPSHOT', repr(str(snapshot)))
        subprocess.run(['openroad', '-exit', '-python', '/dev/stdin'], input=check,
                       text=True, check=True, timeout=15)
        current = json.loads(snapshot.read_text())
        if placement is None:
            placement = current
        assert current == placement, (step.id, current, placement)
        checked.append(step.id)
    if step.id == stop:
        break
assert step.id == stop
assert len(checked) == (4 if replay_placement else 3), checked
assert state.metrics['design__power_grid_violation__count'] == 0, state.metrics
from librelane.steps import Step
Step.factory.get('Checker.PowerGridViolations')(flow.config, state).start(
    step_dir=str(tmp/'check-pdn'))
print('STAGED_SAVED_BRIDGE_PDN_OK fixed SRAM and power connections', flush=True)
"""
            script = script.replace(
                "REPLAY_PLACEMENT",
                repr(
                    bool(os.environ.get("STAGED_BRIDGE_REPLAY_TO_PLACEMENT"))
                ),
            )
            command = [
                "docker",
                "run",
                "--rm",
                "--network",
                "none",
                "--user",
                f"{os.getuid()}:{os.getgid()}",
                "-v",
                f"{root}:{root}",
            ]
            if not pdk.is_relative_to(root):
                command += ["-v", f"{pdk}:{pdk}:ro"]
            image = (
                os.environ.get("STAGED_LIBRELANE_IMAGE")
                or os.environ["STAGED_OPENROAD_IMAGE"]
            )
            command += [
                "--entrypoint",
                "python3",
                image,
                "-c",
                script,
                str(HERE),
                str(pdk),
                directory,
                str(saved),
            ]
            timeout = (
                180
                if os.environ.get("STAGED_BRIDGE_REPLAY_TO_PLACEMENT")
                else 110
            )
            result = subprocess.run(
                command, capture_output=True, text=True, timeout=timeout
            )
            output = result.stdout + result.stderr
            self.assertEqual(result.returncode, 0, output)
            self.assertIn("STAGED_SAVED_BRIDGE_PDN_OK", output)

    @unittest.skipUnless(
        os.environ.get("STAGED_BRIDGE_REPAIR_STATE"),
        "set STAGED_BRIDGE_REPAIR_STATE to replay repair through detailed placement",
    )
    def test_saved_bridge_repair_and_detailed_placement(self):
        root = configure.ROOT
        pdk = Path(os.environ.get("PDK_ROOT", root / "target/pdk")).resolve()
        saved = Path(os.environ["STAGED_BRIDGE_REPAIR_STATE"]).resolve()
        with tempfile.TemporaryDirectory(
            prefix="staged-bridge-dpl-test-", dir=root / "target/tmp"
        ) as directory:
            script = r"""
import json, sys
from pathlib import Path
from librelane.state import State, DesignFormat
sys.path.insert(0, sys.argv[1])
import configure
pdk, tmp, saved = map(Path, sys.argv[2:])
plan = configure.load_plan()
config, regions = configure.make_config(
    root=configure.ROOT, pdk_root=pdk, stage='bridge', plan=plan
)
(tmp/'regions.tcl').write_text(configure.region_data(plan, 'bridge', regions))
flow = configure.staged_flow_class()(config, design_dir=str(tmp), pdk_root=str(pdk))
state = State.load(json.loads(saved.read_text()))
active = False
ran = []
for ordinal, step in enumerate(flow.Steps):
    if step.id == 'OpenROAD.RepairDesignPostGPL':
        active = True
    if not active:
        continue
    state = step(flow.config, state).start(step_dir=str(tmp/(str(ordinal)+'-'+step.id)))
    ran.append(step.id)
    if step.id in ('OpenROAD.RepairDesignPostGPL', 'OpenROAD.DetailedPlacement'):
        logfile = next((tmp/(str(ordinal)+'-'+step.id)).glob('openroad-*.log'))
        log = logfile.read_text()
        assert 'Legalizing using diamond search' in log, log
        assert 'DPL-0033' not in log and 'check failed' not in log, log
    if step.id == 'OpenROAD.DetailedPlacement':
        break
assert ran[0] == 'OpenROAD.RepairDesignPostGPL'
assert ran[-1] == 'OpenROAD.DetailedPlacement'
assert Path(state[DesignFormat.ODB]).is_file()
print('STAGED_SAVED_BRIDGE_DPL_OK repair and strict detailed placement', flush=True)
"""
            command = [
                "docker",
                "run",
                "--rm",
                "--network",
                "none",
                "--user",
                f"{os.getuid()}:{os.getgid()}",
                "-v",
                f"{root}:{root}",
            ]
            if not pdk.is_relative_to(root):
                command += ["-v", f"{pdk}:{pdk}:ro"]
            image = (
                os.environ.get("STAGED_LIBRELANE_IMAGE")
                or os.environ["STAGED_OPENROAD_IMAGE"]
            )
            command += [
                "--entrypoint",
                "python3",
                image,
                "-c",
                script,
                str(HERE),
                str(pdk),
                directory,
                str(saved),
            ]
            result = subprocess.run(
                command, capture_output=True, text=True, timeout=110
            )
            output = result.stdout + result.stderr
            self.assertEqual(result.returncode, 0, output)
            self.assertIn("STAGED_SAVED_BRIDGE_DPL_OK", output)


@unittest.skipUnless(
    os.environ.get("STAGED_OPENROAD_IMAGE"),
    "set STAGED_OPENROAD_IMAGE for real OpenROAD/PDK tests",
)
class OpenROADTests(unittest.TestCase):
    def run_hook(
        self,
        stage,
        mutate=None,
        expect_ok=True,
        *,
        extra_cells=(),
        repair_cells=(),
        legalize=False,
    ):
        plan = configure.load_plan()
        regions = configure.stage_regions(plan, stage)
        if mutate:
            mutate(regions)
        root = configure.ROOT
        pdk = Path(os.environ.get("PDK_ROOT", root / "target/pdk")).resolve()
        refs = pdk / plan["pdk"] / "libs.ref"
        q = configure.tcl_atom
        with tempfile.TemporaryDirectory(
            prefix="staged-or-test-", dir=root / "target/tmp"
        ) as directory:
            tmp = Path(directory)
            data = tmp / "regions.tcl"
            data.write_text(configure.region_data(plan, stage, regions))
            (tmp / "fixture.v").write_text(
                "module fixture(input clk); endmodule\n"
            )
            script = [
                f"read_lef {q(refs / 'sg13cmos5l_stdcell/lef/sg13cmos5l_tech.lef')}",
                f"read_lef {q(refs / 'sg13cmos5l_stdcell/lef/sg13cmos5l_stdcell.lef')}",
                f"read_lef {q(refs / 'sg13cmos5l_sram/lef' / (configure.SRAM + '.lef'))}",
                f"read_verilog {q(tmp / 'fixture.v')}",
                "link_design fixture",
                "set db [ord::get_db]",
                "set block [ord::get_db_block]",
                "initialize_floorplan -die_area {0 0 1724.16 710.64} -core_area {2.88 3.78 1721.28 706.86} -site CoreSite",
                "set master [$db findMaster sg13cmos5l_inv_1]",
            ]
            for name, region in regions.items():
                for prefix in region["prefixes"]:
                    script.append(
                        f"odb::dbInst_create $block $master {q(prefix + '/test')}"
                    )
                if region["kind"] == "bridge":
                    script.append(
                        f"odb::dbInst_create $block [$db findMaster {configure.SRAM}] {q(region['prefixes'][0] + '/sram/u_macro')}"
                    )
            for instance, master in extra_cells:
                script.append(
                    f"odb::dbInst_create $block [$db findMaster {q(master)}] {q(instance)}"
                )
            script += [
                f"source {q(data)}",
                f"source {q(HERE / 'floorplan.tcl')}",
            ]
            if legalize:
                for name, region in regions.items():
                    x0, y0, x1, y1 = region["rect"]
                    for prefix in region["prefixes"]:
                        script += [
                            f"set i [$block findInst {q(prefix + '/test')}]",
                            f"$i setLocation [expr {{int({(x0 + x1) / 2}*[$block getDbUnitsPerMicron])}}] [expr {{int({(y0 + y1) / 2}*[$block getDbUnitsPerMicron])}}]",
                            "$i setPlacementStatus PLACED",
                        ]
                # Exercise the helper-only reload used by the DPL wrapper;
                # reapplying the original floorplan here would be an error.
                script += [
                    "set ::staged_helpers_only 1",
                    f"source {q(HERE / 'floorplan.tcl')}",
                    "unset ::staged_helpers_only",
                    f"source {q(data)}",
                ]
            for instance, master, x, y, owner in repair_cells:
                script += [
                    f"set i [odb::dbInst_create $block [$db findMaster {q(master)}] {q(instance)}]",
                    f"$i setLocation [expr {{int({x}*[$block getDbUnitsPerMicron])}}] [expr {{int({y}*[$block getDbUnitsPerMicron])}}]",
                    "$i setPlacementStatus PLACED",
                ]
            if repair_cells:
                script.append("staged::repair_membership")
                for instance, master, x, y, owner in repair_cells:
                    expected = (
                        f"[$block findGroup staged_{owner}]"
                        if owner
                        else '"NULL"'
                    )
                    script += [
                        f"set i [$block findInst {q(instance)}]",
                        f'if {{[$i getGroup] ne {expected}}} {{error "wrong helper ownership"}}',
                    ]
            if legalize:
                script += [
                    "detailed_placement -use_diamond_legalizer -max_displacement {500 100}",
                    "check_placement -verbose",
                    'puts "STAGED_REPAIRED_DPL_OK"',
                ]
            for name in regions:
                script += [
                    f"set r [$block findRegion staged_{name}]",
                    'if {[$r getRegionType] ne "EXCLUSIVE"} {error "not a fence"}',
                    f"set g [$block findGroup staged_{name}]",
                    'if {[$g getRegion] ne $r} {error "group not attached to region"}',
                    'if {[llength [$g getInsts]] == 0} {error "empty group"}',
                ]
            script.append(f"write_def {q(tmp / 'fixture.def')}")
            script.append('puts "STAGED_TEST_OBJECTS_OK"')
            command = [
                "docker",
                "run",
                "--rm",
                "-i",
                "--network",
                "none",
                "-v",
                f"{root}:{root}",
            ]
            if not pdk.is_relative_to(root):
                command += ["-v", f"{pdk}:{pdk}:ro"]
            command += [
                "--entrypoint",
                "openroad",
                os.environ["STAGED_OPENROAD_IMAGE"],
                "-exit",
                "/dev/stdin",
            ]
            result = subprocess.run(
                command,
                input="\n".join(script) + "\n",
                text=True,
                capture_output=True,
                timeout=30,
            )
            output = result.stdout + result.stderr
            if expect_ok:
                self.assertEqual(result.returncode, 0, output)
                self.assertIn("STAGED_FLOORPLAN_OK", output)
                self.assertIn("STAGED_TEST_OBJECTS_OK", output)
                self.assertEqual(
                    (tmp / "fixture.def").read_text().count("+ TYPE FENCE"),
                    len(regions),
                )
            else:
                self.assertNotIn("STAGED_FLOORPLAN_OK", output)
                self.assertIn("staged:", output)
            return output

    def test_all_stage_actual_fences_rows_and_sram_placement(self):
        for stage in configure.STAGES:
            with self.subTest(stage=stage):
                self.run_hook(stage)

    def test_actual_repair_restores_only_helper_membership(self):
        self.run_hook(
            "cpu",
            repair_cells=(
                (
                    "cpu.u_core.imem.clone",
                    "sg13cmos5l_tiehi",
                    716.213,
                    250.843,
                    "cpu",
                ),
                ("fanout1570", "sg13cmos5l_buf_1", 800, 300, "cpu"),
                ("outside_helper", "sg13cmos5l_buf_1", 20, 20, None),
                ("unmatched_logic", "sg13cmos5l_inv_1", 800, 300, None),
            ),
        )

    def test_actual_repaired_helpers_pass_strict_detailed_placement(self):
        for stage in ("bridge", "full"):
            with self.subTest(stage=stage):
                output = self.run_hook(
                    stage,
                    repair_cells=(
                        (
                            "cpu.u_core.imem.clone",
                            "sg13cmos5l_tiehi",
                            716.213,
                            250.843,
                            "cpu",
                        ),
                        ("fanout1570", "sg13cmos5l_buf_1", 800, 300, "cpu"),
                    ),
                    legalize=True,
                )
                self.assertIn("STAGED_REPAIRED_DPL_OK", output)
                self.assertIn("Legalizing using diamond search", output)

    def test_actual_unmatched_fabric_tie_masters_allowed(self):
        self.run_hook(
            "cpu",
            extra_cells=(
                ("fabric._000_", "sg13cmos5l_tielo"),
                ("fabric._001_", "sg13cmos5l_tiehi"),
                ("fabric.g_bridge[2].g_absent.constant", "sg13cmos5l_tielo"),
            ),
        )

    def test_actual_unmatched_fabric_logic_still_rejected(self):
        for instance in ("fabric._000_", "fabric.TIE_ZERO_fake"):
            with self.subTest(instance=instance):
                output = self.run_hook(
                    "cpu",
                    expect_ok=False,
                    extra_cells=((instance, "sg13cmos5l_inv_1"),),
                )
                self.assertIn(
                    f"unmatched/disabled hierarchy {instance}", output
                )

    def test_actual_unowned_hard_macro_rejected_before_sram_count(self):
        for stage in ("cpu", "full"):
            with self.subTest(stage=stage):
                output = self.run_hook(
                    stage,
                    expect_ok=False,
                    extra_cells=(("unexpected/u_macro", configure.SRAM),),
                )
                self.assertIn(
                    f"unowned hard macro unexpected/u_macro ({configure.SRAM})",
                    output,
                )

    def test_actual_core_bounds_rejected(self):
        self.run_hook(
            "cpu", lambda rs: rs["cpu"].update(rect=[0, 0, 100, 100]), False
        )

    def test_actual_no_usable_rows_rejected(self):
        self.run_hook(
            "cpu",
            lambda rs: rs["cpu"].update(rect=[462, 130, 470, 131]),
            False,
        )

    def test_actual_overlap_rejected(self):
        self.run_hook(
            "bridge",
            lambda rs: rs["bridge_w"].update(rect=rs["cpu"]["rect"]),
            False,
        )

    def test_actual_sram_fit_rejected(self):
        self.run_hook(
            "bridge",
            lambda rs: rs["bridge_w"].update(rect=[50, 154, 100, 200]),
            False,
        )


if __name__ == "__main__":
    unittest.main()
