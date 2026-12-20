import contextlib
from copy import deepcopy
from importlib.util import module_from_spec, spec_from_file_location
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

SPEC = spec_from_file_location("horizon_macos_baseline", Path(__file__).resolve().parents[1] / "collect_baseline.py")
lab = module_from_spec(SPEC)
SPEC.loader.exec_module(lab)


FIXTURE = lab.ROOT / "benchmarks/perf/horizon-m4pro-1080p-rd16.json"


def report():
    horizon = json.loads(FIXTURE.read_text(encoding="utf-8"))
    return {
        "format": "horizon-macos-baseline", "version": 1,
        "created": "2026-12-20T00:00:00+00:00", "hardware": {"model": "VirtualMac2,1"},
        "horizon": horizon, "frames": lab.parse_benchmark(horizon),
        "telemetry": lab.summarize_telemetry({
            "power_status": "available",
            "samples": [{"cpu_w": 2, "gpu_w": 3, "thermal_pressure": "nominal"},
                        {"cpu_w": 4, "thermal_pressure": "fair"}],
        }),
    }


def repeated_report(village_fps):
    source = report()
    conditions = lab.benchmark_conditions(source["horizon"])
    runs = []
    for fps in village_fps:
        frames = deepcopy(source["frames"])
        frames["scenes"]["village"]["low_1pct_fps"] = fps
        runs.append({"frames": frames, "conditions": conditions, "load_avg_1m": None,
                     "telemetry": source["telemetry"]})
    return {**source, "version": 2, "conditions": conditions, "telemetry_mode": "between_runs",
            "runs": runs, **lab.summarize_runs(runs)}


class FrameTests(unittest.TestCase):
    def test_real_upstream_report(self):
        frames = report()["frames"]
        self.assertEqual(set(frames["scenes"]), {"village", "forest", "ocean", "mountain"})
        self.assertEqual(frames["scenes"]["village"]["low_1pct_fps"], 270.644)
        self.assertEqual(frames["aggregate"]["frames"], sum(
            scene["frames"] for scene in frames["scenes"].values()
        ))

    def test_single_block_stutter_uses_horizon_histogram_edges(self):
        fixture = json.loads(FIXTURE.read_text(encoding="utf-8"))
        block = fixture["frames"][0]
        block["histogram"] = [0] * 24
        block["histogram"][15] = 3
        block["histogram"][17] = 2
        block["histogram"][19] = 1
        fixture["frames"] = [block]
        total = lab.parse_benchmark(fixture)["aggregate"]
        for key in lab.FRAME_METRICS:
            self.assertEqual(total[key], block[key])
        self.assertEqual([total[key] for key in lab.STUTTER_METRICS], [6, 3, 1])

    def test_empty_and_non_horizon_reports_fail(self):
        with self.assertRaisesRegex(ValueError, "Formato"):
            lab.parse_benchmark({})
        with self.assertRaisesRegex(ValueError, "no contiene"):
            lab.parse_benchmark({"format": "horizon-benchmark-report", "version": 1, "kind": "game"})


class TelemetryTests(unittest.TestCase):
    def test_powermetrics_distinguishes_package_and_combined_power(self):
        output = """CPU Power: 1200 mW
GPU Power: 2.25 W
ANE Power: 5 mW
Package Power: 4 W
Combined Power (CPU + GPU + ANE): 3455 mW
Current pressure level: Serious
"""
        self.assertEqual(lab.parse_powermetrics(output), {
            "cpu_w": 1.2, "gpu_w": 2.25, "ane_w": 0.005, "package_w": 4,
            "combined_w": 3.455, "thermal_pressure": "serious",
        })

    def test_vm_has_no_power_and_missing_permissions_are_not_fatal(self):
        self.assertEqual(lab.power_command("VirtualMac2,1", False, "arm64"), ("unavailable_in_vm", None))
        with patch.object(lab, "measure", return_value=(1, "", "sudo: a password is required")):
            self.assertEqual(lab.sample_power(["powermetrics"]), ("requires_sudo", {}))
        with patch.object(lab, "measure", return_value=(
            0, "Current pressure level: Nominal", "ERROR: cannot find IODeviceTree:/arm-io/pmgr",
        )):
            self.assertEqual(lab.sample_power(["powermetrics"]), (
                "unavailable_in_vm", {"thermal_pressure": "nominal"},
            ))
        empty = lab.summarize_telemetry({"power_status": "unavailable_in_vm", "samples": []})
        self.assertIsNone(empty["power_w"]["cpu_w"])
        self.assertIsNone(empty["utilization_pct"]["system_gpu_pct"])
        self.assertEqual(empty["thermal_pressure_distribution"], {})

    def test_utilization_and_thermal_fallback(self):
        with patch.object(lab, "read_value", side_effect=["221.4", '"Device Utilization %"=13']):
            self.assertEqual(lab.sample_utilization(7), {
                "horizon_cpu_pct": 221.4, "system_gpu_pct": 13,
            })
        with patch.object(lab, "read_value", side_effect=["No warning recorded", "", "2"]):
            self.assertEqual(lab.sample_thermal(), {"thermal_pressure": "serious"})


class ReportTests(unittest.TestCase):
    def test_repeated_run_statistics_and_markdown_keep_outliers(self):
        data = repeated_report([110, 120, 100, 130, 300])
        village = data["frames"]["scenes"]["village"]["low_1pct_fps"]
        self.assertEqual(village, {"n": 5, "median": 120, "min": 100, "max": 300,
                                   "cv_pct": 54.925})
        data["app"] = data["horizon"]["app"]
        markdown = lab.markdown(data)
        self.assertIn("120 [100–300]; CV 54.925%", markdown)
        self.assertIn("Ejecuciones independientes: 5", markdown)

    def test_repeated_comparison_requires_separated_ranges_and_matching_conditions(self):
        baseline = repeated_report([100, 110, 120])
        checks = [
            ([120, 150, 160], 40, False),  # touching extremes do not clear the spread
            ([121, 151, 161], 41, True),
            ([101, 110, 119], 0, False),
            ([130, 140], 25, None),
        ]
        for values, delta, outside in checks:
            with self.subTest(values=values):
                comparison = lab.compare(baseline, repeated_report(values))
                self.assertEqual(comparison["scenes_delta"]["village"]["low_1pct_fps"], delta)
                self.assertIs(comparison["outside_observed_spread"]["scenes"]["village"]["low_1pct_fps"],
                              outside)
        candidate = repeated_report([121, 151, 161])
        candidate["conditions"]["render_distance"] = 24
        comparison = lab.compare(baseline, candidate)
        self.assertIsNone(comparison["outside_observed_spread"]["scenes"]["village"]["low_1pct_fps"])
        comparison = lab.compare(report(), baseline)
        self.assertIsNone(comparison["outside_observed_spread"]["scenes"]["village"]["low_1pct_fps"])

    def test_repeated_comparison_rejects_different_power_sampling(self):
        baseline = repeated_report([100, 110, 120])
        candidate = repeated_report([130, 140, 150])
        baseline["telemetry_mode"] = candidate["telemetry_mode"] = "live"
        candidate["telemetry"]["power_status"] = "skipped"

        comparison = lab.compare(baseline, candidate)
        self.assertEqual(comparison["power_status_baseline_candidate"], ["available", "skipped"])
        self.assertEqual(comparison["scenes_delta"]["village"]["low_1pct_fps"], 30)
        self.assertIsNone(comparison["outside_observed_spread"]["scenes"]["village"]["low_1pct_fps"])

    def test_does_not_pool_runs_with_different_settings(self):
        data = repeated_report([100, 110, 120])
        data["runs"][1]["conditions"] = {**data["conditions"], "render_distance": 24}
        with self.assertRaisesRegex(ValueError, "condiciones o escenas"):
            lab.summarize_runs(data["runs"])

    def test_json_and_markdown(self):
        data = report()
        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder)
            json_file, markdown_file = lab.write_reports(out, "20261220T000000Z", data)
            self.assertEqual(json_file.name, "baseline-20261220T000000Z.json")
            self.assertEqual(json.loads(json_file.read_text(encoding="utf-8")), data)
            markdown = markdown_file.read_text(encoding="utf-8")
            self.assertIn("| village |", markdown)
            self.assertIn("cpu_w: 3", markdown)
            self.assertIn("nominal: 1, fair: 1", markdown)
            self.assertIn("Temperatura (°C): no medida", markdown)

    def test_compare_command_reports_deltas_and_mismatched_conditions(self):
        baseline = report()
        candidate = deepcopy(baseline)
        candidate["frames"]["scenes"]["village"]["avg_fps"] += 25
        candidate["frames"]["scenes"]["village"]["low_1pct_fps"] -= 5
        candidate["telemetry"]["power_w"]["cpu_w"] += 0.25
        candidate["horizon"]["conditions"]["render_distance"] = 24
        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder)
            before, _ = lab.write_reports(out, "before", baseline)
            after, _ = lab.write_reports(out, "after", candidate)
            stdout = io.StringIO()
            with contextlib.redirect_stdout(stdout):
                self.assertEqual(lab.main(["--compare", str(before), str(after)]), 0)
        diff = json.loads(stdout.getvalue())
        self.assertEqual(diff["scenes_delta"]["village"]["avg_fps"], 25)
        self.assertEqual(diff["scenes_delta"]["village"]["low_1pct_fps"], -5)
        self.assertEqual(diff["power_w_delta"]["cpu_w"], 0.25)
        self.assertIsNone(diff["power_w_delta"]["package_w"])
        self.assertEqual(diff["condition_differences_baseline_candidate"]["render_distance"], [16, 24])

    def test_dry_run_needs_neither_game_nor_resources(self):
        with contextlib.redirect_stdout(io.StringIO()) as stdout:
            self.assertEqual(lab.main(["--dry-run", "--offscreen", "--render-distance", "8"]), 0)
        self.assertIn("--benchmark standard --render-distance 8", stdout.getvalue())
        self.assertTrue(stdout.getvalue().strip().endswith("--offscreen"))

    def test_run_isolates_the_game_and_surfaces_client_errors(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            resources = root / "resources"
            resources.mkdir()
            (resources / "horizon-resources.json").touch()
            fake = root / "horizon-client"
            fake.write_text(f"""#!{sys.executable}
import os
from pathlib import Path
import shutil
import sys
assert sys.argv[1:5] == ["--benchmark", "standard", "--render-distance", "16"]
assert Path(sys.argv[6]).resolve() == Path.cwd().resolve()
assert Path(os.environ["HORIZON_HOME"]).resolve().parent == Path.cwd().resolve().parent
assert "HORIZON_TRACE" not in os.environ
assert "HORIZON_SHADER_PACK_TIMING" not in os.environ
assert "HORIZON_GPU_PASS_DETAIL" not in os.environ
print(Path.cwd())
Path("benchmarks").mkdir()
shutil.copyfile({str(FIXTURE)!r}, "benchmarks/report.json")
""", encoding="utf-8")
            fake.chmod(0o755)
            args = ["--runs", "3", "--horizon-bin", str(fake), "--resources", str(resources),
                    "--output-dir", str(root / "results")]
            with patch.object(lab.sys, "platform", "darwin"), patch.object(lab, "hardware_metadata",
                    return_value={"model": "VirtualMac2,1"}), patch.object(lab, "read_value", return_value=""), \
                    patch.dict(lab.os.environ, {"HORIZON_TRACE": "not-for-the-benchmark",
                                                "HORIZON_SHADER_PACK_TIMING": "1",
                                                "HORIZON_GPU_PASS_DETAIL": "1"}), \
                    patch.object(lab, "collect_telemetry") as live_telemetry:
                with contextlib.redirect_stdout(io.StringIO()) as stdout, contextlib.redirect_stderr(io.StringIO()):
                    self.assertEqual(lab.main(args), 0)
                outputs = stdout.getvalue().splitlines()
                self.assertEqual(len(outputs), 2)
                data = json.loads(Path(outputs[0]).read_text(encoding="utf-8"))
                self.assertEqual(data["telemetry"]["power_status"], "unavailable_in_vm")
                self.assertEqual(len(data["runs"]), 3)
                self.assertEqual(data["frames"]["aggregate"]["low_1pct_fps"]["n"], 3)
                logs = [root / "results" / run["benchmark_log"] for run in data["runs"]]
                self.assertEqual(len({log.read_text().strip() for log in logs}), 3)
                live_telemetry.assert_not_called()
                fake.write_text("#!/bin/sh\nexit 7\n", encoding="utf-8")
                with contextlib.redirect_stderr(io.StringIO()) as stderr:
                    self.assertEqual(lab.main(args), 1)
                self.assertIn("código 7 y 0 informes", stderr.getvalue())


if __name__ == "__main__":
    unittest.main()
