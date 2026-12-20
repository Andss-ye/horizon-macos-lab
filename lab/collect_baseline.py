#!/usr/bin/env python3
"""Run Horizon's standard benchmark with local macOS telemetry."""

import argparse
from collections import Counter
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import re
import shlex
import statistics
import subprocess
import sys
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parents[1]
FRAME_METRICS = (
    "avg_fps", "low_1pct_fps", "low_01pct_fps",
    "p50_ms", "p95_ms", "p99_ms", "p999_ms", "max_ms",
)
STUTTER_METRICS = ("frames_ge_33_33_ms", "frames_ge_50_ms", "frames_ge_100_ms")
POWER = ("cpu_w", "gpu_w", "ane_w", "package_w", "combined_w")
UTILIZATION = ("horizon_cpu_pct", "system_gpu_pct")
POWER_KEYS = {
    "cpu": "cpu_w", "gpu": "gpu_w", "ane": "ane_w",
    "package": "package_w", "combined": "combined_w",
}
PRESSURE = re.compile(
    r"^\s*(?:Current pressure level|Thermal pressure)\s*[:=]\s*([a-z]+)\s*$",
    re.IGNORECASE | re.MULTILINE,
)


def summarize_frames(frames):
    count = sum(frame["frames"] for frame in frames)
    seconds = sum(frame["seconds"] for frame in frames)
    result = {"frames": count, "seconds": round(seconds, 3)}
    for key in FRAME_METRICS:
        result[key] = round(statistics.mean(frame[key] for frame in frames), 3)
    if len(frames) > 1 and seconds:
        result["avg_fps"] = round(count / seconds, 3)
    result["max_ms"] = max(frame["max_ms"] for frame in frames)
    # Report v1 stores counts starting at edges 33.33, 50 and 100 ms.
    for key, index in zip(STUTTER_METRICS, (15, 17, 19)):
        result[key] = sum(sum(frame["histogram"][index:]) for frame in frames)
    return result


def parse_benchmark(report):
    if (report.get("format"), report.get("version"), report.get("kind")) != (
        "horizon-benchmark-report", 1, "game",
    ):
        raise ValueError("Formato de benchmark de Horizon no compatible.")
    frames = report.get("frames")
    if not frames:
        raise ValueError("El benchmark de Horizon no contiene mediciones de fotogramas.")
    scenes = {}
    for frame in frames:
        if len(frame["histogram"]) != 24 or frame["frames"] <= 0:
            raise ValueError("Histograma o recuento de fotogramas no válido.")
        scenes.setdefault(frame["phase"], []).append(frame)
    return {
        "scenes": {name: summarize_frames(samples) for name, samples in scenes.items()},
        "aggregate": summarize_frames(frames),
    }


def parse_powermetrics(output):
    values = {}
    for label, number, unit in re.findall(
        r"^\s*(CPU|GPU|ANE|Package|Combined(?: Power)?(?: \([^\n]*?\))?)"
        r"(?: Power)?\s*:\s*(\d+(?:\.\d+)?)\s*(mW|W)\b",
        output, re.IGNORECASE | re.MULTILINE,
    ):
        key = POWER_KEYS[label.lower().split()[0]]
        values[key] = float(number) / (1000 if unit.lower() == "mw" else 1)
    pressure = PRESSURE.search(output)
    if pressure:
        values["thermal_pressure"] = pressure[1].lower()
    return values


def measure(command):
    try:
        result = subprocess.run(command, capture_output=True, text=True, timeout=5, check=False)
        return result.returncode, result.stdout, result.stderr
    except (OSError, subprocess.TimeoutExpired) as error:
        return 1, "", str(error)


def read_value(*command):
    code, output, _ = measure(command)
    return output.strip() if code == 0 else ""


def hardware_metadata():
    return {
        "cpu": read_value("sysctl", "-n", "machdep.cpu.brand_string") or None,
        "model": read_value("sysctl", "-n", "hw.model") or None,
        "ram_bytes": int(read_value("sysctl", "-n", "hw.memsize") or "0") or None,
        "macos": read_value("sw_vers") or None,
        "display_info": read_value("system_profiler", "-json", "SPDisplaysDataType") or None,
    }


def power_command(model, skip, arch):
    if model and model.lower().startswith("virtualmac"):
        return "unavailable_in_vm", None
    if skip:
        return "skipped", None
    if arch != "arm64":
        return "unavailable", None
    args = [
        "/usr/bin/powermetrics", "--samplers", "cpu_power,gpu_power,thermal,ane_power",
        "-i", "1000", "-n", "1",
    ]
    return "pending", args if os.geteuid() == 0 else ["/usr/bin/sudo", "-n", *args]


def sample_power(command):
    code, output, error = measure(command)
    values = parse_powermetrics(output)
    if any(key in values for key in POWER):
        return "available", values
    message = (output + error).lower()
    if "iodevicetree:/arm-io/pmgr" in message:
        return "unavailable_in_vm", values
    if "sudo" in message or "must be run as root" in message or "permission denied" in message:
        return "requires_sudo", values
    return ("unavailable" if code else "no_power_samples"), values


def sample_utilization(pid):
    values = {}
    cpu = read_value("ps", "-p", str(pid), "-o", "%cpu=")
    if re.fullmatch(r"\d+(?:\.\d+)?", cpu):
        values["horizon_cpu_pct"] = float(cpu)
    gpu = read_value("ioreg", "-r", "-c", "IOAccelerator", "-d", "1")
    gpu_values = re.findall(r'"Device Utilization %"\s*=\s*([0-9]+)', gpu)
    if len(gpu_values) == 1 and int(gpu_values[0]) <= 100:
        values["system_gpu_pct"] = int(gpu_values[0])
    return values


def sample_thermal():
    thermal = read_value("pmset", "-g", "therm")
    pressure = PRESSURE.search(thermal)
    if pressure:
        return {"thermal_pressure": pressure[1].lower()}
    level = read_value("sysctl", "-n", "kern.thermal_pressure")
    if level.isdecimal():
        return {"thermal_pressure": "level_" + level}
    state = read_value(
        "osascript", "-l", "JavaScript", "-e",
        'ObjC.import("Foundation"); $.NSProcessInfo.processInfo.thermalState',
    )
    states = {"0": "nominal", "1": "fair", "2": "serious", "3": "critical"}
    return {"thermal_pressure": states[state]} if state in states else {}


def collect_telemetry(pid, stop, telemetry, power):
    started = time.monotonic()
    while not stop.is_set():
        sample = {"elapsed_s": round(time.monotonic() - started, 3), **sample_utilization(pid)}
        if power:
            telemetry["power_status"], values = sample_power(power)
            sample.update(values)
            if telemetry["power_status"] != "available":
                power = None
        if "thermal_pressure" not in sample:
            sample.update(sample_thermal())
        telemetry["samples"].append(sample)
        stop.wait(max(0, started + len(telemetry["samples"]) - time.monotonic()))


def summarize_telemetry(telemetry):
    samples = telemetry["samples"]
    for name, keys in (("power_w", POWER), ("utilization_pct", UTILIZATION)):
        readings = {key: [sample[key] for sample in samples if key in sample] for key in keys}
        telemetry[name] = {
            key: round(statistics.mean(values), 3) if values else None
            for key, values in readings.items()
        }
    telemetry["thermal_pressure_distribution"] = dict(Counter(
        sample["thermal_pressure"] for sample in samples if "thermal_pressure" in sample
    ))
    telemetry["temperature_c"] = None
    return telemetry


def format_value(value):
    return "no medido" if value is None else f"{value:g}"


def markdown(report):
    telemetry = report["telemetry"]
    rows = [
        "# Línea base de Horizon en macOS", "",
        f"- Fecha (UTC): {report['created']}",
        f"- Equipo: {report['hardware']['model'] or 'desconocido'}",
        f"- Horizonte: `{report['horizon']['app'].get('commit') or 'commit no registrado'}`",
        f"- Condiciones: `{json.dumps(report['horizon']['conditions'], ensure_ascii=False)}`",
        "",
        "| Escena | FPS | 1% low | 0,1% low | p50 ms | p95 ms | p99 ms | Máx. ms | Cuadros ≥ 33,33 / 50 / 100 ms |",
        "|---|---:|---:|---:|---:|---:|---:|---:|---:|",
    ]
    for name, metrics in {**report["frames"]["scenes"], "**Total**": report["frames"]["aggregate"]}.items():
        times = (format_value(metrics[key]) for key in FRAME_METRICS if key != "p999_ms")
        stutter = " / ".join(str(metrics[key]) for key in STUTTER_METRICS)
        rows.append(f"| {name} | {' | '.join(times)} | {stutter} |")
    rows += [
        "", "El total usa cuadros/segundo para FPS, y los lows y percentiles son medias de los bloques;"
        " no son percentiles globales reconstruidos. El máximo es el mayor cuadro registrado.",
        "", "## Telemetría durante la ejecución", "",
        f"- Estado de potencia: `{telemetry['power_status']}`.",
        "- Potencia media (W): " + ", ".join(
            f"{key}: {format_value(value)}" for key, value in telemetry["power_w"].items()
        ),
        "- Utilización media (%): " + ", ".join(
            f"{key}: {format_value(value)}" for key, value in telemetry["utilization_pct"].items()
        ),
        "- Presión térmica (muestras): " + (
            ", ".join(f"{key}: {value}" for key, value in telemetry["thermal_pressure_distribution"].items())
            or "no medida"
        ),
        "- Temperatura (°C): no medida. La presión térmica no es una temperatura.",
    ]
    return "\n".join(rows) + "\n"


def write_reports(output, stamp, report):
    output.mkdir(parents=True, exist_ok=True)
    destination = output / f"baseline-{stamp}"
    json_path, md_path = destination.with_suffix(".json"), destination.with_suffix(".md")
    json_path.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    md_path.write_text(markdown(report), encoding="utf-8")
    return json_path, md_path


def compare(baseline, candidate):
    def delta(before, after):
        return {
            key: round(after[key] - value, 3) if value is not None and after.get(key) is not None else None
            for key, value in before.items()
        }

    conditions = ("scenario", "seed", "render_distance", "simulation_distance", "window", "vsync",
                  "fps_cap", "offscreen", "backend", "repeats", "warmup_s", "power")
    differences = {}
    for key in conditions:
        before = baseline["horizon"]["conditions"].get(key)
        after = candidate["horizon"]["conditions"].get(key)
        if before != after:
            differences[key] = [before, after]
    before_scenes, after_scenes = (run["frames"]["scenes"] for run in (baseline, candidate))
    return {
        "condition_differences_baseline_candidate": differences,
        "scenes_only_in_baseline": sorted(before_scenes.keys() - after_scenes.keys()),
        "scenes_only_in_candidate": sorted(after_scenes.keys() - before_scenes.keys()),
        "scenes_delta": {name: delta(before_scenes[name], after_scenes[name])
                         for name in sorted(before_scenes.keys() & after_scenes.keys())},
        "aggregate_delta": delta(baseline["frames"]["aggregate"], candidate["frames"]["aggregate"]),
        "power_w_delta": delta(baseline["telemetry"]["power_w"], candidate["telemetry"]["power_w"]),
        "utilization_pct_delta": delta(baseline["telemetry"]["utilization_pct"],
                                       candidate["telemetry"]["utilization_pct"]),
    }


def benchmark_command(args, game):
    command = [
        str(args.horizon_bin.resolve()), "--benchmark", "standard",
        "--render-distance", str(args.render_distance), "--game-dir", str(game),
        "--resources", str(args.resources.resolve()),
    ]
    return command + (["--offscreen"] if args.offscreen else [])


def run_benchmark(args):
    if not args.horizon_bin.is_file() or not os.access(args.horizon_bin, os.X_OK):
        raise ValueError(f"No se puede ejecutar {args.horizon_bin}. Compila Horizon o usa --horizon-bin.")
    if not (args.resources / "horizon-resources.json").is_file():
        raise ValueError(f"No hay horizon-resources.json en {args.resources}. Prepara los recursos primero.")
    now = datetime.now(timezone.utc)
    stamp = now.strftime("%Y%m%dT%H%M%S%fZ")
    output = args.output_dir.resolve()
    output.mkdir(parents=True, exist_ok=True)
    log_path = output / f"horizon-{stamp}.log"
    hardware = hardware_metadata()
    status, power = power_command(hardware["model"], args.skip_powermetrics, os.uname().machine)
    telemetry = {"power_status": status, "samples": []}
    with tempfile.TemporaryDirectory(prefix="horizon-baseline-") as work:
        game = Path(work) / "game"
        game.mkdir()
        env = dict(os.environ, HORIZON_NO_AUDIO="1", HORIZON_LAUNCHER_NO_SELF_UPDATE="1")
        for name in ("HORIZON_HOME", "HORIZON_LAUNCHER_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME",
                     "XDG_RUNTIME_DIR"):
            directory = Path(work) / name
            directory.mkdir(mode=0o700)
            env[name] = str(directory)
        command = benchmark_command(args, game)
        print(f"Horizon está ejecutando el benchmark. Registro: {log_path}", file=sys.stderr)
        with log_path.open("w", encoding="utf-8") as log, subprocess.Popen(
            command, cwd=game, env=env, stdout=log, stderr=subprocess.STDOUT,
        ) as process:
            stop = threading.Event()
            sampler = threading.Thread(target=collect_telemetry, args=(process.pid, stop, telemetry, power))
            sampler.start()
            try:
                code = process.wait()
            except KeyboardInterrupt:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                raise
            finally:
                stop.set()
                sampler.join()
        reports = list(game.glob("benchmarks/*.json"))
        if code or len(reports) != 1:
            raise ValueError(f"Horizon terminó con código {code} y {len(reports)} informes; consulta {log_path}.")
        horizon = json.loads(reports[0].read_text(encoding="utf-8"))
    if telemetry["power_status"] == "pending":
        telemetry["power_status"] = "no_power_samples"
    report = {
        "format": "horizon-macos-baseline", "version": 1, "created": now.isoformat(),
        "hardware": hardware, "horizon": horizon, "frames": parse_benchmark(horizon),
        "telemetry": summarize_telemetry(telemetry), "benchmark_log": log_path.name,
    }
    return write_reports(output, stamp, report)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--render-distance", type=int, default=16)
    parser.add_argument("--offscreen", action="store_true")
    parser.add_argument("--resources", type=Path, default=ROOT / ".local/horizon-client/26.4.1")
    parser.add_argument("--horizon-bin", type=Path, default=ROOT / "target/release/horizon-client")
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("--skip-powermetrics", action="store_true")
    parser.add_argument("--output-dir", type=Path, default=ROOT / "lab/results")
    parser.add_argument("--compare", nargs=2, type=Path, metavar=("BASELINE", "CANDIDATE"))
    args = parser.parse_args(argv)
    try:
        if args.compare:
            runs = [json.loads(path.read_text(encoding="utf-8")) for path in args.compare]
            if any((run.get("format"), run.get("version")) != ("horizon-macos-baseline", 1)
                   for run in runs):
                raise ValueError("--compare requiere dos informes del laboratorio, versión 1.")
            print(json.dumps(compare(*runs), ensure_ascii=False, indent=2))
        elif not 2 <= args.render_distance <= 128:
            raise ValueError("--render-distance debe estar entre 2 y 128.")
        elif args.dry_run:
            print(shlex.join(benchmark_command(args, Path("<directorio-aislado>"))))
        elif sys.platform != "darwin":
            raise ValueError("La recopilación de la línea base requiere macOS.")
        else:
            json_path, md_path = run_benchmark(args)
            print(json_path)
            print(md_path)
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as error:
        print(f"Error: {error}", file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        return 130
    return 0


if __name__ == "__main__":
    sys.exit(main())
