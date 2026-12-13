"""Security boundaries of the workflows: pinned external code, inputs kept out of scripts, and
the permissions and secrets each workflow may use. The Python backend's boundaries tested here
(the folder-opening command and the network probe) went with it in 0.6.0 (#285); the core's are
in native/core/tests.
"""
import ast
import json
import os
from pathlib import Path
import re

import pytest
import yaml

ROOT = Path(__file__).resolve().parents[2]
# Workflow file -> the one job that signs build provenance for the release candidates.
ATTESTING_JOBS = {"build-linux.yml": "candidate", "release.yml": "candidate"}


@pytest.mark.parametrize("workflow", sorted((ROOT / ".github/workflows").glob("*.yml")), ids=lambda p: p.name)
def test_workflows_pin_external_code_and_keep_inputs_out_of_scripts(workflow):
    document = yaml.load(workflow.read_text(encoding="utf-8"), Loader=yaml.BaseLoader)
    if workflow.name == "prepare-release.yml":
        assert set(document["on"]) == {"workflow_dispatch"}
        assert document["permissions"] == {"contents": "read", "actions": "read"}
        assert set(document["jobs"]) == {"draft"}
        draft = document["jobs"]["draft"]
        assert draft["permissions"] == {"contents": "write", "actions": "read", "attestations": "read"}
        # Its secrets are the release environment's, which only release/* branches may use
        # (decision 12 of #1541, ADR-020).
        assert draft["environment"] == "release"
        assert "github.repository == 'kein5/astarot'" in draft["if"]
        assert "startsWith(github.ref, 'refs/heads/release/')" in draft["if"]
        commands = "\n".join(step.get("run", "") for step in draft["steps"])
        assert "tools.prepare_release" in commands
        assert "'--draft'" in commands
        assert "release', 'edit'" not in commands
        # The updater signing key (issue #330) reaches one step, which signs the verified files
        # for this version and writes latest.json, and nothing else.
        signing = [step for step in draft["steps"] if "TAURI_SIGNING_PRIVATE_KEY" in step.get("env", {})]
        assert len(signing) == 1
        assert 'build/signing/release/updater-sign "$version" "$file"' in signing[0]["run"]
        assert "cargo build --locked" in commands
        assert "cargo " not in signing[0]["run"]
        assert "tools.updater_manifest" in signing[0]["run"]
        assert "--require-verification" in signing[0]["run"]
    elif workflow.name == "pages.yml":
        # Deploying to GitHub Pages needs pages:write and id-token:write. Only the
        # deploy job gets them, only on the default branch in this repository, never for a PR.
        assert document["permissions"] == {"contents": "read"}
        assert set(document["jobs"]) == {"build", "deploy"}
        assert "permissions" not in document["jobs"]["build"]
        deploy = document["jobs"]["deploy"]
        assert deploy["permissions"] == {"pages": "write", "id-token": "write"}
        assert "github.repository == 'kein5/astarot'" in deploy["if"]
        assert "github.ref == format('refs/heads/{0}', github.event.repository.default_branch)" in deploy["if"]
        assert "github.event_name != 'pull_request'" in deploy["if"]
        assert all("run" not in step for step in deploy["steps"])
    elif workflow.name == "release-draft-auto.yml":
        # Issue #417, ADR-020: a manual run on a release/X.Y branch starts the candidate workflows
        # and prepare-release.yml, which keeps every check. It may start workflows; it cannot write
        # the repository or publish.
        assert set(document["on"]) == {"workflow_dispatch"}
        assert document["permissions"] == {"contents": "read"}
        assert set(document["jobs"]) == {"draft"}
        job = document["jobs"]["draft"]
        assert job["permissions"] == {"contents": "read", "actions": "write"}
        for condition in ("github.repository == 'kein5/astarot'",
                          "startsWith(github.ref, 'refs/heads/release/')"):
            assert condition in job["if"], condition
        commands = "\n".join(step.get("run", "") for step in job["steps"])
        assert "tools.release_automation draft" in commands
        assert "gh release" not in commands and "gh pr" not in commands
    elif workflow.name == "update-channels.yml":
        # Issue #466: a published release points the beta update channel at the newest release. It
        # writes one file on the branch updater-channels through the API, and publishes nothing.
        assert set(document["on"]) == {"release", "workflow_dispatch"}
        assert document["on"]["release"] == {"types": ["published"]}
        assert document["permissions"] == {"contents": "read"}
        assert set(document["jobs"]) == {"beta"}
        job = document["jobs"]["beta"]
        assert job["permissions"] == {"contents": "write"}
        assert "github.repository == 'kein5/astarot'" in job["if"]
        commands = "\n".join(step.get("run", "") for step in job["steps"])
        assert commands.strip() == "python3 -m tools.update_channels beta"
        assert all(step.get("with", {}).get("persist-credentials") == "false"
                   for step in job["steps"] if step.get("uses", "").startswith("actions/checkout@"))
    elif workflow.name == "publish-badges.yml":
        # Publishes shields.io endpoint JSON files on the `badges` branch after voice-tests.yml
        # completes on the default branch. It runs from the default branch's copy, never on pull
        # requests, and writes only through tools.test_badges publish.
        assert set(document["on"]) == {"workflow_run", "workflow_dispatch"}
        assert document["on"]["workflow_run"] == {"workflows": ["CI: tests and checks"], "types": ["completed"]}
        assert document["permissions"] == {"contents": "read"}
        assert set(document["jobs"]) == {"publish"}
        job = document["jobs"]["publish"]
        assert job["permissions"] == {"actions": "read", "contents": "write"}
        for condition in ("github.repository == 'kein5/astarot'",
                          "github.event.workflow_run.event == 'push'",
                          "github.event.workflow_run.head_branch == github.event.repository.default_branch",
                          "github.event.workflow_run.head_repository.full_name == github.repository",
                          "github.ref == format('refs/heads/{0}', github.event.repository.default_branch)"):
            assert condition in job["if"], condition
        commands = "\n".join(step.get("run", "") for step in job["steps"])
        assert "python3 -m tools.test_badges publish" in commands
        assert all(step.get("with", {}).get("persist-credentials") == "false"
                   for step in job["steps"] if step.get("uses", "").startswith("actions/checkout@"))
    elif workflow.name == "ci-failures.yml":
        # The weekly count of CI failures (the CI audit of 2026-11-22, item 7) and the list of
        # flaky tests (#1073): it reads the runs, their jobs and logs and the earlier weekly runs'
        # artifacts, writes its job summary and an artifact of its own, and runs no input of anyone's.
        assert set(document["on"]) == {"schedule", "workflow_dispatch"}
        assert document["permissions"] == {"contents": "read"}
        assert set(document["jobs"]) == {"count"}
        job = document["jobs"]["count"]
        assert job["permissions"] == {"contents": "read", "actions": "read"}
        assert "github.repository == 'kein5/astarot'" in job["if"]
        commands = [step["run"].strip() for step in job["steps"] if "run" in step]
        assert commands == ["python3 -m tools.ci_failures --days 7 --json build/flaky-tests/flaky-tests.json",
                            "python3 tools/flaky_tests.py --overdue build/flaky-tests/flaky-tests.json"]
        uploads = [step for step in job["steps"] if step.get("uses", "").startswith("actions/upload-artifact@")]
        assert [step["with"]["path"] for step in uploads] == ["build/flaky-tests/flaky-tests.json"]
        assert all(step.get("with", {}).get("persist-credentials") == "false"
                   for step in job["steps"] if step.get("uses", "").startswith("actions/checkout@"))
    elif workflow.name == "pipeline-latency.yml":
        # Issue #738: after voice-tests.yml it sends the pipeline's measured times to Bencher. It
        # runs from the default branch's copy of the file, never a pull request's, checks out
        # nothing, and sends only default-branch pushes and this repository's pull requests. Its
        # job may read the measuring run's artifacts and write the Bencher check and comment,
        # nothing else; the Bencher key reaches the two sending steps, and the step that sees
        # whether it is set.
        assert set(document["on"]) == {"workflow_run"}
        assert document["on"]["workflow_run"] == {"workflows": ["CI: tests and checks"], "types": ["completed"]}
        assert document["permissions"] == {"contents": "read"}
        assert set(document["jobs"]) == {"send"}
        job = document["jobs"]["send"]
        assert job["permissions"] == {"actions": "read", "checks": "write", "pull-requests": "write"}
        for condition in ("github.repository == 'kein5/astarot'",
                          "github.event.workflow_run.head_repository.full_name == github.repository",
                          "github.event.workflow_run.head_branch == github.event.repository.default_branch"):
            assert condition in job["if"], condition
        assert all(not step.get("uses", "").startswith("actions/checkout@") for step in job["steps"])
        assert "secrets." not in json.dumps({key: value for key, value in job.items() if key != "steps"})
        keyed = [step for step in job["steps"] if "BENCHER_API_KEY" in step.get("env", {})]
        assert len(keyed) == 2
        assert all(step["run"].startswith("bencher run ") and "--error-on-alert" not in step["run"] for step in keyed)
    elif workflow.name == "bencher-measures.yml":
        # Issue #738: gives the two Bencher measures their units, by hand and on the default branch
        # only. It checks out nothing, and the Bencher key reaches one step, which runs bencher
        # measure commands and nothing else.
        assert set(document["on"]) == {"workflow_dispatch"}
        assert document["permissions"] == {"contents": "read"}
        assert set(document["jobs"]) == {"measures"}
        job = document["jobs"]["measures"]
        assert "permissions" not in job
        for condition in ("github.repository == 'kein5/astarot'",
                          "github.ref == format('refs/heads/{0}', github.event.repository.default_branch)"):
            assert condition in job["if"], condition
        assert all(not step.get("uses", "").startswith("actions/checkout@") for step in job["steps"])
        keyed = [step for step in job["steps"] if "BENCHER_API_KEY" in step.get("env", {})]
        assert len(keyed) == 1
        commands = [line.strip() for line in keyed[0]["run"].splitlines() if "bencher " in line]
        assert commands and all(re.search(r"(^|\s)bencher measure (view|update|create|list) ", command)
                                for command in commands), commands
    elif workflow.name == "scorecard.yml":
        # OpenSSF Scorecard publishes its results for the README badge. The Scorecard API accepts
        # them only from a workflow that keeps its rules (ossf/scorecard-action's "Workflow
        # Restrictions"), so these pin them: no env or defaults, read-only at the top, id-token in
        # the one job, a runner label from the API's list, and only its four actions, no run step.
        # The API also takes the default branch only, and the job runs nowhere else.
        assert set(document["on"]) == {"branch_protection_rule", "push", "schedule", "workflow_dispatch"}
        assert document["on"]["push"] == {"branches": ["develop", "main"]}
        assert document["permissions"] == {"contents": "read"}
        assert "env" not in document and "defaults" not in document
        assert set(document["jobs"]) == {"analysis"}
        job = document["jobs"]["analysis"]
        assert job["permissions"] == {"security-events": "write", "id-token": "write",
                                      "contents": "read", "actions": "read"}
        assert job["if"] == (
            "github.repository == 'kein5/astarot' && "
            "(github.event_name == 'schedule' || "
            "github.ref == format('refs/heads/{0}', github.event.repository.default_branch))"
        )
        assert job["runs-on"] == "ubuntu-latest"
        for key in ("env", "defaults", "container", "services"):
            assert key not in job, key
        assert [step["uses"].split("@")[0] for step in job["steps"]] == [
            "actions/checkout", "ossf/scorecard-action", "actions/upload-artifact", "github/codeql-action/upload-sarif"]
        assert job["steps"][0]["with"]["persist-credentials"] == "false"
        assert job["steps"][1]["with"] == {"results_file": "results.sarif", "results_format": "sarif",
                                           "publish_results": "true"}
    elif workflow.name in ATTESTING_JOBS:
        # The candidate job signs build provenance (second security audit SEC-04): only that job
        # gets id-token and attestations, and only a manual run uses them.
        assert document["permissions"] == {"contents": "read"}
        for name, job in document["jobs"].items():
            if name != ATTESTING_JOBS[workflow.name]:
                assert "permissions" not in job, name
                continue
            assert job["permissions"] == {"contents": "read", "id-token": "write", "attestations": "write"}
            attest = [step for step in job["steps"] if step.get("uses", "").startswith("actions/attest-build-provenance@")]
            assert len(attest) == 1
            assert attest[0]["if"] == "github.event_name == 'workflow_dispatch'"
            assert attest[0]["with"]["subject-path"].endswith("release-candidate/*")
            # A cache may serve pull request runs only: a manual run builds the release
            # candidate, and it builds without caches.
            for step in job["steps"]:
                if re.match(r"(actions/cache|Swatinem/rust-cache)(/[\w-]+)?@", step.get("uses", "")):
                    assert step.get("if") == "github.event_name == 'pull_request'", step.get("name", step["uses"])
    else:
        assert document["permissions"] == {"contents": "read"}
        assert all("permissions" not in job for job in document["jobs"].values())
    for job in document["jobs"].values():
        for step in job.get("steps", []):
            if "uses" in step and not step["uses"].startswith("./"):
                assert re.fullmatch(r"[\w-]+/[\w./-]+@[0-9a-f]{40}", step["uses"]), step["uses"]
            assert "${{" not in step.get("run", ""), step.get("name", workflow.name)
            # Repository secrets: only the updater signing step of the release draft and its check of
            # immutable releases (issue #1018) use any, and the Bencher key the steps of
            # pipeline-latency.yml that send with it and the one step of bencher-measures.yml.
            if "secrets." in json.dumps(step):
                assert workflow.name in ("prepare-release.yml", "pipeline-latency.yml", "bencher-measures.yml"), step.get("name")
                if workflow.name == "prepare-release.yml" and "IMMUTABLE_RELEASES_READ_TOKEN" in json.dumps(step):
                    # The settings token reads one setting, in a step that runs nothing else.
                    assert step["env"] == {"GH_TOKEN": "${{ secrets.IMMUTABLE_RELEASES_READ_TOKEN }}"}
                    assert step["run"].strip() == "python -m tools.prepare_release immutable-releases"
                    assert "secrets." not in json.dumps({key: value for key, value in step.items() if key != "env"})
                elif workflow.name == "prepare-release.yml":
                    assert set(step["env"]) == {"TAURI_SIGNING_PRIVATE_KEY", "TAURI_SIGNING_PRIVATE_KEY_PASSWORD"}
                else:
                    assert set(re.findall(r"secrets\.\w+", json.dumps(step))) == {"secrets.BENCHER_API_KEY"}, step.get("name")
                    assert "secrets." not in json.dumps({key: value for key, value in step.items() if key != "env"})


@pytest.mark.parametrize("action", sorted((ROOT / ".github/actions").glob("*/action.yml")), ids=lambda p: p.parent.name)
def test_composite_actions_pin_external_code_and_keep_inputs_out_of_scripts(action):
    # The rules for the workflows' steps hold in this repository's own actions too: release.yml
    # builds the Windows package through .github/actions/windows-package.
    document = yaml.load(action.read_text(encoding="utf-8"), Loader=yaml.BaseLoader)
    assert document["runs"]["using"] == "composite"
    for step in document["runs"]["steps"]:
        if "uses" in step and not step["uses"].startswith("./"):
            assert re.fullmatch(r"[\w-]+/[\w./-]+@[0-9a-f]{40}", step["uses"]), step["uses"]
        assert "${{" not in step.get("run", ""), step.get("name", action.parent.name)
        assert "secrets." not in json.dumps(step), step.get("name", action.parent.name)


def test_workflow_run_triggers_follow_a_workflow_that_exists():
    # workflow_run finds the workflow it follows by its name, not by its file. A workflow renamed
    # without its followers stops them without an error: publish-badges.yml still followed
    # "VRCT-VOX voice contracts (no models)" after voice-tests.yml was renamed, and never ran.
    documents = {path.name: yaml.load(path.read_text(encoding="utf-8"), Loader=yaml.BaseLoader)
                 for path in sorted((ROOT / ".github/workflows").glob("*.yml"))}
    names = {document["name"] for document in documents.values()}
    followed = {file_name: document["on"]["workflow_run"]["workflows"]
                for file_name, document in documents.items()
                if isinstance(document["on"], dict) and "workflow_run" in document["on"]}
    assert followed
    for file_name, workflows in followed.items():
        for name in workflows:
            assert name in names, f"{file_name} follows {name!r}, and no workflow has that name"


# The workflows that build the release candidates. Their manual runs are the candidates.
RELEASE_BUILDS = ("build-linux.yml", "release.yml")
DEFAULT_BRANCH_ONLY = "${{ github.ref == format('refs/heads/{0}', github.event.repository.default_branch) }}"
PULL_REQUESTS_ONLY = "${{ github.event_name == 'pull_request' }}"


def test_caches_are_saved_on_the_default_branch_only_and_not_restored_by_a_candidate_build():
    # The Actions caches hold 10 GB for the repository: pull requests read the default branch's
    # caches and save none (decision 3 of #1541). A manual run of a candidate workflow builds the
    # release candidate, so it restores no cache, of the Rust build or of the tools, and neither do
    # the composite actions those workflows use (decision 4).
    workflows = {path.name: yaml.load(path.read_text(encoding="utf-8"), Loader=yaml.BaseLoader)
                 for path in sorted((ROOT / ".github/workflows").glob("*.yml"))}
    release_actions = {step["uses"][2:] for name in RELEASE_BUILDS for job in workflows[name]["jobs"].values()
                       for step in job.get("steps", []) if step.get("uses", "").startswith("./.github/actions/")}
    sources = [(name, name in RELEASE_BUILDS, [step for job in document["jobs"].values() for step in job.get("steps", [])])
               for name, document in workflows.items()]
    for action in sorted((ROOT / ".github/actions").glob("*/action.yml")):
        folder = action.parent.relative_to(ROOT).as_posix()
        document = yaml.load(action.read_text(encoding="utf-8"), Loader=yaml.BaseLoader)
        sources.append((folder, folder in release_actions, document["runs"]["steps"]))
    assert release_actions
    caches = 0
    for source, release, steps in sources:
        for step in steps:
            uses, settings = step.get("uses", ""), step.get("with", {})
            assert not uses.startswith("actions/cache"), source
            if uses.startswith("Swatinem/rust-cache@"):
                caches += 1
                assert settings.get("save-if") == DEFAULT_BRANCH_ONLY, source
                if release:
                    assert step.get("if") == "github.event_name == 'pull_request'", source
            elif uses.startswith("jdx/mise-action@") and settings.get("cache") != "false":
                caches += 1
                assert settings.get("cache_save") == DEFAULT_BRANCH_ONLY, source
                if release:
                    assert settings.get("cache") == PULL_REQUESTS_ONLY, source
    assert caches


def test_python_packages_come_from_uv_lock_with_their_hashes_and_as_wheels():
    # Every Python package a workflow or composite action installs comes from uv.lock, checked
    # against its hash and without building a source distribution (decision 10 of #1541): a
    # build would run the package's own scripts.
    paths = [*sorted((ROOT / ".github/workflows").glob("*.yml")), *sorted((ROOT / ".github/actions").glob("*/action.yml"))]
    installs = 0
    for path in paths:
        document = yaml.load(path.read_text(encoding="utf-8"), Loader=yaml.BaseLoader)
        steps = document["runs"]["steps"] if "runs" in document else [
            step for job in document["jobs"].values() for step in job.get("steps", [])]
        for step in steps:
            for line in step.get("run", "").splitlines():
                if re.search(r"\bpip install\b", line):
                    installs += 1
                    assert line.strip().startswith("uv pip install "), (path.name, line)
                    assert "--require-hashes" in line and "--no-build" in line and " -r " in line, (path.name, line)
                elif re.search(r"\b(uv sync|uv run)\b", line):
                    assert "--locked" in line and "--no-build" in line, (path.name, line)
    assert installs


# npm's commands that install a project's dependencies, and with them run the dependencies'
# install scripts unless told not to.
NPM_INSTALLS = {"ci", "clean-install", "install-ci-test", "cit", "install", "i", "add", "install-test", "it"}
NPM_INSTALL_LINE = re.compile(r"\bnpm\s+(?:-\S+\s+)*(?:" + "|".join(sorted(NPM_INSTALLS, key=len, reverse=True)) + r")(?:\s|$)")
# The npm projects: the folders with a package-lock.json, each with its own .npmrc (npm reads the
# .npmrc of the folder with the nearest package.json).
NPM_PROJECTS = ("site", "site/motion")
# The dependencies whose install scripts (preinstall, install, postinstall; npm marks them
# "hasInstallScript" in the lock file) would run without --ignore-scripts, with what the script
# does. None of them is needed, so nothing runs them. A dependency that brings in a new one fails
# the test below until someone has read its script and recorded it here.
INSTALL_SCRIPTS = {
    "site": {},
    "site/motion": {
        "esbuild": "Checks the platform binary (@remotion/bundler).",
    },
}
# Folders the search for package-lock.json files does not enter.
NOT_PROJECTS = {".git", "node_modules", "target", "build", "dist", ".venv"}


def npm_install_argv(path):
    """The npm install commands a Python tool builds as argument lists: their constant words."""
    for node in ast.walk(ast.parse(path.read_text(encoding="utf-8"), filename=str(path))):
        if not isinstance(node, (ast.List, ast.Tuple)) or not node.elts:
            continue
        first = node.elts[0]
        if not (isinstance(first, ast.Constant) and first.value == "npm"):
            continue
        words = [item.value for item in node.elts if isinstance(item, ast.Constant) and isinstance(item.value, str)]
        if next((word for word in words[1:] if not word.startswith("-")), None) in NPM_INSTALLS:
            yield words


def test_npm_installs_run_no_install_scripts():
    # Every npm install of a workflow, a composite action or a tool skips the dependencies'
    # install scripts (decision 11 of #1541): none is needed (INSTALL_SCRIPTS), and a script would
    # run code from the registry on the runner or the developer's PC.
    installs = 0
    for path in [*sorted((ROOT / ".github/workflows").glob("*.yml")), *sorted((ROOT / ".github/actions").glob("*/action.yml"))]:
        document = yaml.load(path.read_text(encoding="utf-8"), Loader=yaml.BaseLoader)
        steps = document["runs"]["steps"] if "runs" in document else [
            step for job in document["jobs"].values() for step in job.get("steps", [])]
        for step in steps:
            for line in step.get("run", "").splitlines():
                if NPM_INSTALL_LINE.search(line):
                    installs += 1
                    assert "--ignore-scripts" in line, (path.name, line)
    assert installs
    tool_installs = 0
    for path in sorted((ROOT / "tools").rglob("*")):
        if not path.is_file() or "__pycache__" in path.parts:
            continue
        if path.suffix == ".py":
            for words in npm_install_argv(path):
                tool_installs += 1
                assert "--ignore-scripts" in words, (path.relative_to(ROOT).as_posix(), words)
        elif path.suffix in {".sh", ".ps1", ".mjs", ".js", ".bat", ".cmd"}:
            for line in path.read_text(encoding="utf-8").splitlines():
                if NPM_INSTALL_LINE.search(line):
                    tool_installs += 1
                    assert "--ignore-scripts" in line, (path.relative_to(ROOT).as_posix(), line)
    # Only the site workflow needs npm.
    assert tool_installs == 0


def test_npm_projects_skip_install_scripts_and_record_the_dependencies_that_have_them():
    # A developer's own npm ci or npm install skips the install scripts too: each project's .npmrc
    # sets ignore-scripts. That setting also skips the pre- and post- scripts of npm run, so no
    # package.json has any, nor install scripts of its own.
    locks = set()
    for folder, subfolders, files in os.walk(ROOT):
        subfolders[:] = [name for name in subfolders if name not in NOT_PROJECTS]
        if "package-lock.json" in files:
            project = Path(folder).relative_to(ROOT).as_posix()
            locks.add("" if project == "." else project)
    assert locks == set(NPM_PROJECTS) == set(INSTALL_SCRIPTS)
    for project in NPM_PROJECTS:
        folder = ROOT / project
        settings = [line.strip() for line in (folder / ".npmrc").read_text(encoding="utf-8").splitlines()]
        assert "ignore-scripts=true" in settings, project
        scripts = json.loads((folder / "package.json").read_text(encoding="utf-8")).get("scripts", {})
        own = {"preinstall", "install", "postinstall", "prepare", "preprepare", "postprepare", "dependencies"}
        assert not own & set(scripts), (project, sorted(own & set(scripts)))
        hooks = [name for name in scripts for prefix in ("pre", "post")
                 if name.startswith(prefix) and name[len(prefix):] in scripts]
        assert not hooks, (project, hooks)
        packages = json.loads((folder / "package-lock.json").read_text(encoding="utf-8"))["packages"]
        found = {path.rpartition("node_modules/")[2] for path, entry in packages.items() if entry.get("hasInstallScript")}
        # A difference means a dependency with an install script came in or left: read what the
        # script does and record it in INSTALL_SCRIPTS, or remove the entry that is gone.
        assert found == set(INSTALL_SCRIPTS[project]), (project or "(root)", sorted(found))
