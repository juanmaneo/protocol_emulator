#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Test the public runner API without Docker, a PDK, or LibreLane.

python3 -B scripts/librelane/staged/run_test.py
"""

import fcntl
import io
import json
import os
import shutil
import signal

# suspicious-subprocess-import: only exception/result fixtures, no
# launches.
import subprocess  # ruff: ignore[suspicious-subprocess-import]
import sys
import tempfile
import unittest
from collections.abc import Mapping, Sequence
from concurrent.futures import ThreadPoolExecutor
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, patch

# Direct execution and discovery load this file without a package.
if not __package__:
    sys.path.insert(0, str(Path(__file__).resolve().parents[3]))

from scripts.librelane.staged import run


# too-many-public-methods: retain the established unittest discovery
# API.
class RunnerTests(unittest.TestCase):  # ruff: ignore[too-many-public-methods]
    """Exercise runner safety gates, metrics, and bounded execution."""

    def setUp(self) -> None:
        """Prepare isolated fixtures for each test."""
        scratch = run.ROOT / "target" / "tmp" / "staged-run"
        scratch.mkdir(parents=True, exist_ok=True)
        self.temporary = tempfile.TemporaryDirectory(
            prefix="test-", dir=scratch
        )
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.scratch = self.root / "target" / "tmp" / "staged-run"
        (self.root / "target" / "pdk" / "ihp-sg13cmos5l").mkdir(parents=True)
        self.resources: run.Resources = {
            "disk_free_bytes": 10 * run.GIB,
            "memory_available_bytes": 12 * run.GIB,
            "memory_limit_bytes": 8 * run.GIB,
            "memory_headroom_bytes": run.HEADROOM,
        }

    def config(self, stage: str = "cpu", **extra: object) -> Path:
        """Write raw JSON config with explicit overrides."""
        path = run.config_path(self.root, stage)
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps({"DESIGN_NAME": "test", **extra}))
        return path

    def job(
        self, stage: str = "cpu", tag: str = "20261210T000000.000000Z-test"
    ) -> Path:
        """Create a run directory with an empty flow directory."""
        job = self.scratch / "runs" / stage / tag
        job.mkdir(parents=True)
        (job / "flow").mkdir()
        return job

    @staticmethod
    def state(
        flow: Path,
        step: str = "34-openroad-detailedplacement",
        metrics: Mapping[str, object] | None = None,
        *,
        odb: bool = True,
    ) -> Path:
        """Write state JSON, optionally without its database."""
        directory = flow / step
        directory.mkdir(parents=True, exist_ok=True)
        database = directory / "design.odb"
        if odb:
            database.touch()
        path = directory / "state_out.json"
        path.write_text(
            json.dumps(
                {
                    "odb": str(database),
                    "metrics": metrics
                    or {
                        "design__instance__area": 123,
                        "design__instance__count": 10,
                        "design__violations": 0,
                        "design__instance__overlap__count": 0,
                        "design__instance__padding__count": 0,
                        "design__power_grid_violation__count": 0,
                        "design__power_grid_violation__count__net:VPWR": 0,
                        "design__power_grid_violation__count__net:VGND": 0,
                    },
                }
            )
        )
        return path

    def success(
        self,
        stage: str = "cpu",
        tag: str = "20261210T000000.000000Z-test",
        *,
        step: str = "34-openroad-detailedplacement",
        metrics: Mapping[str, object] | None = None,
    ) -> Path:
        """Create prior-stage success evidence with state JSON."""
        config = self.config(stage)
        job = self.job(stage, tag)
        self.state(job / "flow", step, metrics)
        run.save_receipt(
            job / "receipt.json",
            {
                "status": "succeeded",
                "stage": stage,
                "rc": 0,
                "timed_out": False,
                "placement_successful": True,
                "config_sha256": run.fingerprint(config),
            },
        )
        return job

    def read_receipt(self, path: Path) -> dict[str, run.JsonValue]:
        """Read receipt JSON and verify its required object shape."""
        value = run.read_json(path)
        if not isinstance(value, dict):
            self.fail(f"Expected a receipt object in {path}, got {value!r}")
        return value

    def invoke(self, args: Sequence[str]) -> tuple[int, str, str]:
        """Run the public CLI entry point with captured output."""
        output, errors = io.StringIO(), io.StringIO()
        with (
            patch.object(run, "ROOT", self.root),
            redirect_stdout(output),
            redirect_stderr(errors),
        ):
            rc = run.main(args)
        return rc, output.getvalue(), errors.getvalue()

    def test_timeout_bounds(self) -> None:
        """Check timeout bounds."""
        for value in ("0", "1201", "-1", "nan", "1.5"):
            with (
                self.subTest(value=value),
                redirect_stderr(io.StringIO()),
                self.assertRaises(SystemExit),
            ):
                run.parser().parse_args(["--stage", "cpu", "--timeout", value])
        self.assertEqual(run.timeout_arg("1200"), 1200)
        self.assertEqual(run.timeout_arg("1"), 1)

    def test_exact_step_validation(self) -> None:
        """Check exact step validation."""
        for step in (
            "placement",
            "OpenROAD.Place",
            "openroad.globalplacement",
            "Magic.DRC",
        ):
            with (
                self.subTest(step=step),
                redirect_stderr(io.StringIO()),
                self.assertRaises(SystemExit),
            ):
                run.parser().parse_args(["--stage", "cpu", "--to", step])
        self.assertIn("OpenROAD.GlobalPlacement", run.STEPS)
        self.assertIn("OpenROAD.DetailedPlacement", run.STEPS)

    def test_confirmation_before_any_external_call_or_write(self) -> None:
        """Check confirmation before any external call or write."""
        with patch.object(subprocess, "run") as external:
            rc, _, error = self.invoke(["--stage", "cpu"])
        self.assertEqual(rc, 2)
        self.assertIn("--confirm-ready", error)
        external.assert_not_called()
        self.assertFalse(self.scratch.exists())

    def test_missing_config(self) -> None:
        """Check missing config."""
        with self.assertRaisesRegex(run.RunError, "Missing generated config"):
            run.check_config(run.config_path(self.root, "cpu"))

    def test_custom_flow_refused(self) -> None:
        """Check custom flow refused."""
        for meta in (
            {"flow": ["Yosys.Synthesis"]},
            {"flow": "Other"},
            {
                "flow": "Classic",
                "substituting_steps": {"Yosys.Synthesis": None},
            },
        ):
            with self.subTest(meta=meta), self.assertRaises(run.RunError):
                run.check_config(self.config(meta=meta))

    def staged_config(self) -> tuple[Path, Path]:
        """Create a staged config and its fingerprinted RTL source."""
        path = self.config(meta={"flow": "StagedClassic"})
        source = self.root / "design.sv"
        source.write_text("module design; endmodule\n")
        for name in ("floorplan-wrapper.tcl", "regions.tcl"):
            (path.parent / name).write_text("# generated fixture\n")
        (path.parent / "manifest.json").write_text(
            json.dumps(
                {
                    "pdk_root": str(self.root / "target/pdk"),
                    "source_sha256": {str(source): run.fingerprint(source)},
                }
            )
        )
        return path, source

    def test_staged_manifest_detects_changed_rtl(self) -> None:
        """Check staged manifest detects changed rtl."""
        path, source = self.staged_config()
        self.assertEqual(run.check_config(path), run.fingerprint(path))
        source.write_text("changed RTL")
        with self.assertRaisesRegex(run.RunError, "manifest is stale"):
            run.check_config(path)

    def test_staged_worker_uses_generator_api_with_preserved_hooks(
        self,
    ) -> None:
        """Preserve generator hooks when constructing the worker."""
        self.staged_config()
        job = self.job()
        flow_class = Mock()
        flow_class.Steps = [SimpleNamespace(id=step) for step in run.STEPS]
        factory = Mock(return_value=flow_class)
        module = SimpleNamespace(staged_flow_class=factory)
        set_tpe = Mock()
        environments: list[dict[str, str]] = []
        instance: Mock = flow_class.return_value

        def construct_flow(*_args: object, **_kwargs: object) -> Mock:
            executor: ThreadPoolExecutor = set_tpe.call_args.args[0]
            self.assertEqual(
                executor.submit(str, "active").result(),
                "active",
                "The executor must accept work during flow construction.",
            )
            environments.append(
                {key: os.environ[key] for key in run.THREAD_ENV}
            )
            return instance

        flow_class.side_effect = construct_flow
        with (
            patch.object(
                run, "ThreadPoolExecutor", wraps=ThreadPoolExecutor
            ) as executor_factory,
            patch.dict(
                sys.modules,
                {
                    "configure": module,
                    "librelane.common": SimpleNamespace(set_tpe=set_tpe),
                },
            ),
            patch.dict(
                os.environ,
                {
                    "STAGED_RUN_CONTAINER": "1",
                    "_OPENLANE_MAX_CORES": "128",
                    "OMP_NUM_THREADS": "128",
                    "PDK_ROOT": str(self.root / "target/pdk"),
                },
            ),
        ):
            rc, _, error = self.invoke(
                [
                    "--stage",
                    "cpu",
                    "--confirm-ready",
                    "--_flow-dir",
                    str(job / "flow"),
                ]
            )
        self.assertEqual((rc, error), (0, ""))
        factory.assert_called_once_with()
        self.assertEqual(
            flow_class.call_args.kwargs["config_override_strings"],
            ["OPENROAD_THREADS=4", "STA_THREADS=4"],
        )
        set_tpe.assert_called_once()
        executor_factory.assert_called_once_with(max_workers=4)
        executor: ThreadPoolExecutor = set_tpe.call_args.args[0]
        with self.assertRaisesRegex(RuntimeError, "cannot schedule"):
            executor.submit(str)
        self.assertEqual(environments, [run.THREAD_ENV])
        flow_class.return_value.start.assert_called_once_with(
            tag=job.name,
            to="OpenROAD.DetailedPlacement",
            _force_run_dir=str(job / "flow"),
            overwrite=False,
        )

    def test_classic_worker_caps_jobs_and_shuts_down_after_flow_error(
        self,
    ) -> None:
        """Cap worker concurrency and shut down after flow failure."""
        self.config(OPENROAD_THREADS=128, STA_THREADS=128)
        job = self.job()
        flow_class = Mock()
        flow_class.Steps = [SimpleNamespace(id=step) for step in run.STEPS]
        flow_class.return_value.start.side_effect = run.RunError("flow failed")
        get_flow = Mock(return_value=flow_class)
        set_tpe = Mock()
        with (
            patch.object(
                run, "ThreadPoolExecutor", wraps=ThreadPoolExecutor
            ) as executor_factory,
            patch.dict(
                sys.modules,
                {
                    "librelane.common": SimpleNamespace(set_tpe=set_tpe),
                    "librelane.flows": SimpleNamespace(
                        Flow=SimpleNamespace(
                            factory=SimpleNamespace(get=get_flow)
                        )
                    ),
                },
            ),
            patch.dict(
                os.environ,
                {
                    "STAGED_RUN_CONTAINER": "1",
                    "PDK_ROOT": str(self.root / "target/pdk"),
                },
            ),
        ):
            rc, _, error = self.invoke(
                [
                    "--stage",
                    "cpu",
                    "--confirm-ready",
                    "--_flow-dir",
                    str(job / "flow"),
                ]
            )
        self.assertEqual(rc, 2)
        self.assertIn("flow failed", error)
        get_flow.assert_called_once_with("Classic")
        set_tpe.assert_called_once()
        executor_factory.assert_called_once_with(max_workers=4)
        executor: ThreadPoolExecutor = set_tpe.call_args.args[0]
        with self.assertRaisesRegex(RuntimeError, "cannot schedule"):
            executor.submit(str)
        self.assertEqual(
            flow_class.call_args.kwargs["config_override_strings"],
            ["OPENROAD_THREADS=4", "STA_THREADS=4"],
        )

    def test_worker_cannot_run_unconfirmed_on_host(self) -> None:
        """Check worker cannot run unconfirmed on host."""
        job = self.job()
        with patch.dict(os.environ, {"STAGED_RUN_CONTAINER": ""}):
            rc, _, error = self.invoke(
                [
                    "--stage",
                    "cpu",
                    "--confirm-ready",
                    "--_flow-dir",
                    str(job / "flow"),
                ]
            )
        self.assertEqual(rc, 2)
        self.assertIn("requires the confirmed Docker launcher", error)

    def test_cpu_has_no_prior_gate(self) -> None:
        """Check cpu has no prior gate."""
        self.assertEqual(run.check_prior(self.root, self.scratch, "cpu"), {})

    def test_missing_prior_blocks_all_later_stages(self) -> None:
        """Check missing prior blocks all later stages."""
        for stage in ("bridge", "etpu", "full"):
            with self.subTest(stage=stage), self.assertRaises(run.RunError):
                run.check_prior(self.root, self.scratch, stage)

    def test_valid_prior_placement_allows_bridge(self) -> None:
        """Check valid prior placement allows bridge."""
        job = self.success()
        self.assertEqual(
            run.check_prior(self.root, self.scratch, "bridge"),
            {"cpu": str(job / "receipt.json")},
        )

    def test_global_placement_diagnostic_does_not_unlock_next_stage(
        self,
    ) -> None:
        """Reject global placement as prior-stage success evidence."""
        job = self.success(step="28-openroad-globalplacement")
        metrics = run.collect_metrics(job / "flow")
        self.assertTrue(metrics["last_metrics"])
        self.assertIsNone(metrics["placement_metrics_source"])
        with self.assertRaisesRegex(run.RunError, "DetailedPlacement"):
            run.check_prior(self.root, self.scratch, "bridge")
        # Recompute legacy success flags without modifying the archived
        # receipt.
        rc, output, error = self.invoke(["--stage", "cpu", "--status"])
        self.assertEqual((rc, error), (0, ""))
        self.assertFalse(json.loads(output)["placement_successful"])
        self.assertTrue(
            self.read_receipt(job / "receipt.json")["placement_successful"]
        )

    def test_reported_legalization_or_power_grid_violations_block_next_stage(
        self,
    ) -> None:
        """Block advancement on legalization or PDN violations."""
        keys = (
            "design__violations",
            "design__instance__overlap__count",
            "design__instance__padding__count",
            "dpl__padding__violations",
            "design__power_grid_violation__count",
            "design__power_grid_violation__count__net:VPWR",
            "design__power_grid_violation__count__net:VGND",
        )
        values = (
            1,
            -1,
            float("nan"),
            float("inf"),
            -float("inf"),
            "0",
            None,
            False,
            True,
        )
        for index, (key, value) in enumerate(
            (key, value) for key in keys for value in values
        ):
            with self.subTest(key=key, value=value):
                job = self.success(
                    tag=f"test-{index:03}",
                    metrics={
                        "design__instance__area": 123,
                        "design__violations": 0,
                        "design__power_grid_violation__count": 0,
                        key: value,
                    },
                )
                metrics = run.collect_metrics(job / "flow")
                self.assertTrue(metrics["placement_metrics_source"])
                self.assertFalse(
                    run.successful_placement(
                        self.read_receipt(job / "receipt.json"), metrics
                    )
                )
                with self.assertRaisesRegex(
                    run.RunError, "zero reported legalization violations"
                ):
                    run.check_prior(self.root, self.scratch, "bridge")

    def test_missing_aggregate_counters_block_next_stage_and_status(
        self,
    ) -> None:
        """Treat missing aggregate counters as unknown, not success."""
        cases = (
            {"design__instance__area": 123},
            {"design__instance__area": 123, "design__violations": 0},
            {
                "design__instance__area": 123,
                "design__power_grid_violation__count": 0,
            },
        )
        for index, metrics in enumerate(cases):
            with self.subTest(metrics=metrics):
                job = self.success(tag=f"test-{index:03}", metrics=metrics)
                receipt_path = job / "receipt.json"
                before = receipt_path.read_bytes()
                collected = run.collect_metrics(job / "flow")
                self.assertTrue(collected["placement_metrics_source"])
                self.assertFalse(
                    run.successful_placement(
                        self.read_receipt(receipt_path), collected
                    )
                )
                with self.assertRaises(run.RunError):
                    run.check_prior(self.root, self.scratch, "bridge")
                rc, output, error = self.invoke(["--stage", "cpu", "--status"])
                self.assertEqual((rc, error), (0, ""))
                self.assertFalse(json.loads(output)["placement_successful"])
                self.assertEqual(receipt_path.read_bytes(), before)

    def test_partial_metrics_cannot_supply_missing_completed_state_counters(
        self,
    ) -> None:
        """Keep partial metrics separate from completed state."""
        job = self.success(metrics={"design__instance__area": 123})
        dump = job / "flow/34-openroad-detailedplacement/or_metrics_out.json"
        dump.write_text(
            json.dumps(
                {
                    "design__violations": 0,
                    "design__power_grid_violation__count": 0,
                }
            )
        )
        collected = run.collect_metrics(job / "flow")
        self.assertEqual(collected["last_metrics"]["design__violations"], 0)
        self.assertNotIn("design__violations", collected["placement_metrics"])
        self.assertFalse(
            run.successful_placement(
                self.read_receipt(job / "receipt.json"), collected
            )
        )

    def test_zero_required_counters_allow_absent_optional_violation_metrics(
        self,
    ) -> None:
        """Allow omitted optional counters after required zeros."""
        cases: tuple[Mapping[str, object], ...] = (
            {
                "design__instance__area": 123,
                "design__violations": 0.0,
                "design__power_grid_violation__count": 0.0,
            },
            {
                "design__instance__area": 123,
                "design__violations": 0,
                "design__instance__overlap__count": 0,
                "design__instance__padding__count": 0,
                "design__power_grid_violation__count": 0,
                "design__power_grid_violation__count__net:VPWR": 0,
                "design__power_grid_violation__count__net:VGND": 0,
                "dpl__padding__left": 2,
                "dpl__padding__right": 2,
            },
        )
        for index, metrics in enumerate(cases):
            with self.subTest(metrics=metrics):
                job = self.success(tag=f"test-{index:03}", metrics=metrics)
                self.assertEqual(
                    run.check_prior(self.root, self.scratch, "bridge"),
                    {"cpu": str(job / "receipt.json")},
                )

    def test_full_requires_every_prior(self) -> None:
        """Check full requires every prior."""
        self.success("cpu")
        self.success("bridge")
        with self.assertRaises(run.RunError):
            run.check_prior(self.root, self.scratch, "full")
        self.success("etpu")
        self.assertEqual(
            tuple(run.check_prior(self.root, self.scratch, "full")),
            ("cpu", "bridge", "etpu"),
        )

    def test_latest_failure_blocks_old_success(self) -> None:
        """Check latest failure blocks old success."""
        self.success()
        latest = self.success(tag="20261210T010000.000000Z-test")
        path = latest / "receipt.json"
        receipt = self.read_receipt(path)
        receipt.update(rc=1, status="failed")
        run.save_receipt(path, receipt)
        with self.assertRaisesRegex(run.RunError, "latest cpu"):
            run.check_prior(self.root, self.scratch, "bridge")

    def test_timeout_with_metrics_does_not_unlock_next_stage(self) -> None:
        """Check timeout with metrics does not unlock next stage."""
        job = self.success()
        path = job / "receipt.json"
        receipt = self.read_receipt(path)
        receipt.update(timed_out=True)
        run.save_receipt(path, receipt)
        with self.assertRaises(run.RunError):
            run.check_prior(self.root, self.scratch, "bridge")

    def test_changed_config_invalidates_prior(self) -> None:
        """Check changed config invalidates prior."""
        self.success()
        self.config(DESIGN_NAME="changed")
        with self.assertRaisesRegex(run.RunError, "unchanged"):
            run.check_prior(self.root, self.scratch, "bridge")

    def test_skip_io_partial_and_missing_odb_are_not_placement(self) -> None:
        """Check skip io partial and missing odb are not placement."""
        flow = self.job() / "flow"
        self.state(flow, "24-openroad-globalplacementskipio")
        directory = flow / "34-openroad-detailedplacement"
        directory.mkdir()
        (directory / "or_metrics_out.json").write_text(
            '{"design__instance__area": 10}'
        )
        self.assertFalse(run.collect_metrics(flow)["placement_metrics_source"])
        self.state(flow, odb=False)
        self.assertFalse(run.collect_metrics(flow)["placement_metrics_source"])

    def test_latest_metrics_by_step_not_filename_or_mtime(self) -> None:
        """Check latest metrics by step not filename or mtime."""
        flow = self.job() / "flow"
        detailed = self.state(
            flow,
            "34-openroad-detailedplacement",
            {"design__instance__area": 200},
        )
        self.state(flow, "06-yosys-synthesis", {"design__instance__area": 100})
        metrics = run.collect_metrics(flow)
        self.assertEqual(metrics["last_metrics_source"], str(detailed))
        self.assertEqual(
            metrics["placement_metrics"]["design__instance__area"], 200
        )

    def test_malformed_partial_metrics_ignored(self) -> None:
        """Check malformed partial metrics ignored."""
        flow = self.job() / "flow"
        state = self.state(flow)
        (state.parent / "bad_metrics.json").write_text('{"broken":')
        self.assertEqual(
            run.collect_metrics(flow)["last_metrics_source"], str(state)
        )

    def test_infinity_is_portable_json(self) -> None:
        """Check infinity is portable json."""
        text = run.dump_json(
            {"metrics": {"slack": float("inf"), "other": float("nan")}}
        )
        self.assertEqual(json.loads(text)["metrics"]["slack"], "inf")
        self.assertNotIn("Infinity", text)

    def test_argv_mounts_real_external_pdk_and_caps_threads(self) -> None:
        """Check argv mounts real external pdk and caps threads."""
        job = self.job()
        external_pdk = self.root.parent / "external pdk"
        argv = run.docker_argv(
            root=self.root,
            pdk=external_pdk,
            job=job,
            name="name",
            image_id="sha256:test",
            stage="cpu",
            to="OpenROAD.GlobalPlacement",
            resources=self.resources,
        )
        self.assertIn(f"{external_pdk}:{external_pdk}:ro", argv)
        self.assertIn("--pull=never", argv)
        self.assertIn("MAX_CORES=4", argv)
        self.assertIn("_OPENLANE_MAX_CORES=4", argv)
        self.assertNotIn("--override-config", argv)
        for key in run.THREAD_ENV:
            self.assertIn(f"{key}=4", argv)
        self.assertEqual(argv[argv.index("--cpus") + 1], "4")
        self.assertEqual(argv[argv.index("--memory") + 1], str(8 * run.GIB))
        self.assertIn(str(job / "flow"), argv)
        self.assertNotIn("--overwrite", argv)

    def test_disk_preflight(self) -> None:
        """Check disk preflight."""
        with (
            patch.object(shutil, "disk_usage") as disk,
            patch.object(run, "available_memory", return_value=12 * run.GIB),
        ):
            disk.return_value.free = 4 * run.GIB - 1
            with self.assertRaisesRegex(run.RunError, "Disk preflight"):
                run.preflight(self.root)
            disk.return_value.free += 1
            self.assertEqual(
                run.preflight(self.root)["memory_limit_bytes"], 8 * run.GIB
            )

    def test_memory_preflight_preserves_headroom(self) -> None:
        """Check memory preflight preserves headroom."""
        with (
            patch.object(shutil, "disk_usage") as disk,
            patch.object(run, "available_memory", return_value=4 * run.GIB),
        ):
            disk.return_value.free = 10 * run.GIB
            with self.assertRaisesRegex(run.RunError, "headroom"):
                run.preflight(self.root)

    def test_dry_run_read_only_and_no_launch(self) -> None:
        """Check dry run read only and no launch."""
        self.config()
        before = sorted(str(path) for path in self.root.rglob("*"))
        with (
            patch.object(run, "preflight", return_value=self.resources),
            patch.object(run, "inspect_image", return_value="sha256:test"),
            patch.object(subprocess, "Popen") as launch,
        ):
            rc, output, error = self.invoke(
                ["--stage", "cpu", "--dry-run", "--timeout", "17"]
            )
        self.assertEqual((rc, error), (0, ""))
        plan = json.loads(output)
        self.assertEqual(plan["status"], "planned")
        self.assertEqual(plan["timeout_seconds"], 17)
        self.assertIsInstance(plan["docker_argv"], list)
        launch.assert_not_called()
        self.assertEqual(
            before, sorted(str(path) for path in self.root.rglob("*"))
        )

    def test_dry_run_still_refuses_out_of_order_stage(self) -> None:
        """Check dry run still refuses out of order stage."""
        self.config("bridge")
        with patch.object(run, "inspect_image") as inspect:
            rc, _, _ = self.invoke(["--stage", "bridge", "--dry-run"])
        self.assertEqual(rc, 2)
        inspect.assert_not_called()

    def test_concurrent_launch_refused(self) -> None:
        """Check concurrent launch refused."""
        self.config()
        self.scratch.mkdir(parents=True)
        with (self.scratch / "active.lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            with (
                patch.object(run, "preflight", return_value=self.resources),
                patch.object(run, "inspect_image", return_value="sha256:test"),
                patch.object(subprocess, "Popen") as launch,
            ):
                rc, _, error = self.invoke(
                    ["--stage", "cpu", "--confirm-ready"]
                )
        self.assertEqual(rc, 2)
        self.assertIn("Another staged run", error)
        launch.assert_not_called()
        self.assertFalse((self.scratch / "runs").exists())

    def test_memory_headroom_uses_cgroup_ancestor_limit(self) -> None:
        """Check memory headroom uses cgroup ancestor limit."""
        files = {
            "/proc/meminfo": "MemAvailable: 33554432 kB\n",
            "/proc/self/cgroup": "0::/parent/child\n",
            "/sys/fs/cgroup/memory.max": "max",
            "/sys/fs/cgroup/memory.current": "0",
            "/sys/fs/cgroup/parent/memory.max": str(12 * run.GIB),
            "/sys/fs/cgroup/parent/memory.current": str(5 * run.GIB),
            "/sys/fs/cgroup/parent/child/memory.max": "max",
            "/sys/fs/cgroup/parent/child/memory.current": str(run.GIB),
        }

        def read_text(path: Path, **_kwargs: object) -> str:
            return files[str(path)]

        def is_file(path: Path) -> bool:
            return str(path) in files

        with (
            patch.object(Path, "read_text", read_text),
            patch.object(Path, "is_file", is_file),
        ):
            self.assertEqual(run.available_memory(), 7 * run.GIB)

    def test_inspect_requires_digest_and_never_pulls(self) -> None:
        """Check inspect requires digest and never pulls."""
        result = subprocess.CompletedProcess(
            [],
            0,
            json.dumps([{"Id": "sha256:test", "RepoDigests": [run.IMAGE]}]),
            "",
        )
        with patch.object(subprocess, "run", return_value=result) as command:
            self.assertEqual(run.inspect_image(), "sha256:test")
        self.assertEqual(
            command.call_args.args[0],
            ["docker", "image", "inspect", run.IMAGE],
        )
        result.stdout = '[{"Id":"wrong","RepoDigests":[]}]'
        with (
            patch.object(subprocess, "run", return_value=result),
            self.assertRaises(run.RunError),
        ):
            run.inspect_image()

    def execute_case(
        self,
        result: int | None = None,
        error: BaseException | None = None,
        *,
        step: str = "34-openroad-detailedplacement",
        metrics: Mapping[str, object] | None = None,
    ) -> tuple[int, dict[str, run.JsonValue], Mock]:
        """Execute a mocked Docker client and read receipt JSON."""
        job = self.job()
        self.state(job / "flow", step, metrics)
        receipt: dict[str, object] = {
            "status": "running",
            "rc": None,
            "docker_rc": None,
            "timed_out": False,
            "disclaimer": run.DISCLAIMER,
        }
        with (
            patch.object(subprocess, "Popen") as popen,
            patch.object(
                run, "stop_container", return_value={"rc": 0}
            ) as cleanup,
        ):
            process = popen.return_value
            process.wait.side_effect = error
            process.wait.return_value = result
            process.poll.return_value = result if result is not None else -9
            process.returncode = result if result is not None else -9
            rc = run.execute(
                argv=["docker", "run", "mocked"],
                job=job,
                receipt=receipt,
                timeout=1,
                name="test-container",
            )
        return rc, self.read_receipt(job / "receipt.json"), cleanup

    def test_success_receipt_and_status(self) -> None:
        """Check success receipt and status."""
        rc, receipt, cleanup = self.execute_case(result=0)
        self.assertEqual(rc, 0)
        self.assertTrue(receipt["placement_successful"])
        self.assertEqual(receipt["docker_rc"], 0)
        self.assertIn("elapsed_seconds", receipt)
        disclaimer = receipt["disclaimer"]
        if not isinstance(disclaimer, str):
            self.fail("The receipt disclaimer must be a string.")
        self.assertIn("no DRC", disclaimer)
        cleanup.assert_not_called()
        rc, output, _ = self.invoke(["--stage", "cpu", "--status"])
        self.assertEqual(rc, 0)
        self.assertEqual(
            json.loads(output)["last_metrics"]["design__instance__area"], 123
        )

    def test_global_placement_rc0_keeps_diagnostics_without_placement_success(
        self,
    ) -> None:
        """Retain global diagnostics without claiming success."""
        rc, receipt, cleanup = self.execute_case(
            result=0, step="28-openroad-globalplacement"
        )
        self.assertEqual(rc, 0)
        self.assertEqual(receipt["status"], "succeeded")
        self.assertTrue(receipt["last_metrics"])
        self.assertIsNone(receipt["placement_metrics_source"])
        self.assertFalse(receipt["placement_successful"])
        cleanup.assert_not_called()

    def test_detailed_placement_rc0_missing_counters_is_not_successful(
        self,
    ) -> None:
        """Reject success when required counters are absent."""
        rc, receipt, cleanup = self.execute_case(
            result=0, metrics={"design__instance__area": 123}
        )
        self.assertEqual(rc, 0)
        self.assertTrue(receipt["placement_metrics_source"])
        self.assertFalse(receipt["placement_successful"])
        cleanup.assert_not_called()

    def test_detailed_placement_rc0_with_overlaps_is_not_successful(
        self,
    ) -> None:
        """Reject placement success when overlaps are reported."""
        rc, receipt, cleanup = self.execute_case(
            result=0,
            metrics={
                "design__instance__area": 123,
                "design__violations": 0,
                "design__power_grid_violation__count": 0,
                "design__instance__overlap__count": 2,
            },
        )
        self.assertEqual(rc, 0)
        self.assertTrue(receipt["placement_metrics_source"])
        self.assertFalse(receipt["placement_successful"])
        status_rc, output, error = self.invoke(["--stage", "cpu", "--status"])
        self.assertEqual((status_rc, error), (0, ""))
        self.assertFalse(json.loads(output)["placement_successful"])
        cleanup.assert_not_called()

    def test_power_grid_violation_in_rc0_run_is_not_successful(self) -> None:
        """Check power grid violation in rc0 run is not successful."""
        rc, receipt, cleanup = self.execute_case(
            result=0,
            metrics={
                "design__instance__area": 123,
                "design__violations": 0,
                "design__power_grid_violation__count": 0,
                "design__power_grid_violation__count__net:VPWR": 34,
            },
        )
        self.assertEqual(rc, 0)
        self.assertTrue(receipt["placement_metrics_source"])
        self.assertFalse(receipt["placement_successful"])
        status_rc, output, error = self.invoke(["--stage", "cpu", "--status"])
        self.assertEqual((status_rc, error), (0, ""))
        self.assertFalse(json.loads(output)["placement_successful"])
        cleanup.assert_not_called()

    def test_failure_receipt_keeps_metrics_without_success_claim(self) -> None:
        """Check failure receipt keeps metrics without success claim."""
        rc, receipt, cleanup = self.execute_case(result=3)
        self.assertEqual(rc, 3)
        self.assertFalse(receipt["placement_successful"])
        self.assertTrue(receipt["last_metrics"])
        cleanup.assert_called_once_with("test-container")

    def test_timeout_removes_daemon_container_and_records_partial_metrics(
        self,
    ) -> None:
        """Clean up timed-out containers and retain partial metrics."""
        rc, receipt, cleanup = self.execute_case(
            error=subprocess.TimeoutExpired("docker", 1)
        )
        self.assertEqual(rc, 124)
        self.assertTrue(receipt["timed_out"])
        self.assertFalse(receipt["placement_successful"])
        self.assertTrue(receipt["last_metrics_source"])
        cleanup.assert_called_once_with("test-container")

    def test_timeout_also_kills_stuck_docker_client(self) -> None:
        """Check timeout also kills stuck docker client."""
        job = self.job()
        receipt: dict[str, object] = {
            "status": "running",
            "rc": None,
            "timed_out": False,
        }
        with (
            patch.object(subprocess, "Popen") as popen,
            patch.object(run, "stop_container", return_value={"rc": 0}),
            patch.object(os, "killpg") as kill,
        ):
            process = popen.return_value
            process.pid = 12345
            process.poll.return_value = None
            process.wait.side_effect = [
                subprocess.TimeoutExpired("docker", 1),
                -9,
            ]
            process.returncode = -9
            self.assertEqual(
                run.execute(
                    argv=["docker"],
                    job=job,
                    receipt=receipt,
                    timeout=1,
                    name="name",
                ),
                124,
            )
        kill.assert_called_once_with(12345, signal.SIGKILL)
        self.assertEqual(process.wait.call_args.kwargs["timeout"], 5)

    def test_interrupt_cleanup(self) -> None:
        """Check interrupt cleanup."""
        rc, receipt, cleanup = self.execute_case(
            error=InterruptedError("signal")
        )
        self.assertEqual(rc, 130)
        self.assertEqual(receipt["status"], "interrupted")
        cleanup.assert_called_once_with("test-container")

    def test_launch_failure_receipt(self) -> None:
        """Check launch failure receipt."""
        job = self.job()
        receipt: dict[str, object] = {
            "status": "running",
            "rc": None,
            "timed_out": False,
        }
        with (
            patch.object(
                subprocess,
                "Popen",
                side_effect=FileNotFoundError("docker"),
            ),
            patch.object(run, "stop_container", return_value={"rc": 1}),
        ):
            self.assertEqual(
                run.execute(
                    argv=["docker"],
                    job=job,
                    receipt=receipt,
                    timeout=1,
                    name="name",
                ),
                127,
            )
        self.assertEqual(
            self.read_receipt(job / "receipt.json")["status"], "failed"
        )

    def test_unique_run_directory_never_reused(self) -> None:
        """Check unique run directory never reused."""
        job = self.job()
        marker = job / "keep"
        marker.write_text("preserve")
        with self.assertRaises(FileExistsError):
            job.mkdir(exist_ok=False)
        self.assertEqual(marker.read_text(), "preserve")


if __name__ == "__main__":
    unittest.main(verbosity=2)
