"""The checks the branch rulesets require, by the names GitHub gives the jobs. A job renamed
without its ruleset leaves every pull request waiting for a check that never comes. The trunk
requires the first four; release/* branches also require the two candidates (decision 7 of #1541
named the Linux candidate; ADR-020)."""
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[2]
REQUIRED = {
    "headless (ubuntu-latest)", "headless (windows-latest)", "commit-conventions", "dependency-review",
    "Linux candidate (not a release)", "Windows candidate (not a release)",
}


def check_names():
    """The names of the checks the workflows' jobs report: the job's name or ID, and for a matrix
    of one list, one check per value, as "<name> (<value>)"."""
    names = set()
    for path in sorted((ROOT / ".github/workflows").glob("*.yml")):
        document = yaml.load(path.read_text(encoding="utf-8"), Loader=yaml.BaseLoader)
        for job_id, job in document["jobs"].items():
            name = job.get("name", job_id)
            matrix = job.get("strategy", {}).get("matrix", {})
            values = [value for key, value in matrix.items() if key not in ("include", "exclude")]
            if len(values) == 1 and isinstance(values[0], list) and "${{" not in name:
                names.update(f"{name} ({value})" for value in values[0])
            else:
                names.add(name)
    return names


def test_every_required_check_is_reported_by_a_job():
    missing = REQUIRED - check_names()
    assert not missing, f"no job reports {sorted(missing)}; change the rulesets with the job"


def test_the_two_candidates_name_their_platform():
    names = check_names()
    assert "candidate" not in names
    assert {"Linux candidate (not a release)", "Windows candidate (not a release)"} <= names


def test_windows_credential_commands_have_independent_exit_codes():
    workflow = ROOT / ".github/workflows/voice-tests.yml"
    steps = yaml.load(workflow.read_text(encoding="utf-8"), Loader=yaml.BaseLoader)["jobs"]["core-integration"]["steps"]
    commands = [step.get("run", "").strip() for step in steps
                if step.get("if") == "runner.os == 'Windows'" and step.get("continue-on-error", "false") == "false"]
    for target in ("--lib credential_manager", "--test secret_store"):
        assert commands.count(f"cargo test --locked --manifest-path native/core/Cargo.toml {target} -- --ignored") == 1
