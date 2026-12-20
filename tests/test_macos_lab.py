from importlib.util import module_from_spec, spec_from_file_location
from pathlib import Path


def load_tests(loader, _tests, _pattern):
    path = Path(__file__).resolve().parents[1] / "lab/tests/test_collect_baseline.py"
    spec = spec_from_file_location("horizon_macos_lab_tests", path)
    module = module_from_spec(spec)
    spec.loader.exec_module(module)
    return loader.loadTestsFromModule(module)
