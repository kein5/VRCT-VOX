"""Start the CPUI app of a built package and see its main window drawn.

The CPUI app (native/app), which the packages carry from 0.9.0, draws its windows itself: there
is no WebDriver to ask. It writes "Main window is ready" to its start-up log once the window is
shown (native/app/src/main.rs), and the window is then looked at as the X server shows it.
Nothing is downloaded, no microphone is opened and no usage event is sent.
"""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import time

READY = 'Main window is ready'
TITLE = '^ASTAROT$'


def isolated_environment(home, **extra):
    """The environment of a first start in `home`: the package's XDG folders are under it."""
    home = Path(home)
    folders = {'HOME': home, 'XDG_CONFIG_HOME': home / '.config', 'XDG_DATA_HOME': home / '.local/share',
               'XDG_CACHE_HOME': home / '.cache', 'XDG_STATE_HOME': home / '.local/state'}
    for folder in folders.values():
        folder.mkdir(parents=True, exist_ok=True)
    env = {key: value for key, value in os.environ.items()
           if not key.startswith(('ASTAROT_', 'VRCT_')) or key in ('ASTAROT_TEST_XVFB',)}
    env.update({key: str(value) for key, value in folders.items()})
    # The settings folder named, as docs/spec/ipc-protocol.md asks of a release build tested with
    # its own XDG folders: the app then keeps out of the single-instance check, and an ASTAROT
    # running on the same D-Bus session does not take the start as its own second launch.
    env.update(ASTAROT_CONFIG_DIR=str(folders['XDG_CONFIG_HOME'] / 'astarot'), ASTAROT_TELEMETRY='off', **extra)
    # X11 only: the CI display is Xvfb, and a Wayland socket left in the environment would be
    # preferred to it.
    env.pop('WAYLAND_DISPLAY', None)
    return env


def startup_log(home):
    """Where a Linux package's app writes its start-up log: the settings folder's logs/."""
    return Path(home) / '.config/astarot/logs/startup.log'


def _session_of(window):
    """The session of the process that owns `window` (_NET_WM_PID, which winit sets), or None."""
    owner = subprocess.run(['xdotool', 'getwindowpid', window], capture_output=True, text=True, timeout=5)
    try:
        stat = Path('/proc', owner.stdout.strip(), 'stat').read_text(encoding='utf-8')
        # The fields after the command's name: state, parent, process group, session.
        return int(stat.rsplit(')', 1)[1].split()[3])
    except (OSError, ValueError, IndexError):
        return None


def _window(session):
    """The main window of a process in `session`. The app starts a session of its own, and an
    AppImage's runtime starts the app as its child in it: another ASTAROT on the same display is
    never the one looked at."""
    found = subprocess.run(['xdotool', 'search', '--onlyvisible', '--name', TITLE],
                           capture_output=True, text=True, timeout=5)
    ids = [window for window in found.stdout.split() if _session_of(window) == session]
    if len(ids) != 1:
        return None
    geometry = subprocess.check_output(['xdotool', 'getwindowgeometry', '--shell', ids[0]], text=True, timeout=5)
    size = {key: int(value) for key, value in re.findall(r'^(WIDTH|HEIGHT)=(\d+)$', geometry, re.M)}
    return ids[0] if size.get('WIDTH', 0) >= 500 and size.get('HEIGHT', 0) >= 300 else None


def _stop(process):
    try:
        os.killpg(process.pid, signal.SIGTERM)
    except ProcessLookupError:
        return
    try:
        process.wait(timeout=10)
    except subprocess.TimeoutExpired:
        os.killpg(process.pid, signal.SIGKILL)
        process.wait(timeout=10)


@contextmanager
def running_cpui(command, output, *, env_extra=None, timeout=60):
    """Keep the session alive for checks on its own main window."""
    output = Path(output)
    home = output / 'home with spaces'
    env = isolated_environment(home, **(env_extra or {}))
    log = startup_log(home)
    log.unlink(missing_ok=True)
    capture = [shutil.which('magick'), 'import'] if shutil.which('magick') else [shutil.which('import')]
    assert capture[0] and shutil.which('xdotool'), 'install ImageMagick and xdotool for the window check'
    with (output / 'cpui-start.log').open('w') as console:
        process = subprocess.Popen([str(command)], env=env, cwd=output, stdout=console,
                                   stderr=subprocess.STDOUT, start_new_session=True)
        try:
            deadline = time.monotonic() + timeout
            window = None
            while time.monotonic() < deadline:
                if process.poll() is not None:
                    console.flush()
                    said = (output / 'cpui-start.log').read_text(encoding='utf-8', errors='replace').splitlines()
                    raise AssertionError(f'the app exited with {process.returncode} before its window was ready; '
                                         f'its last output: {said[-20:]}')
                if log.is_file() and READY in log.read_text(encoding='utf-8', errors='replace'):
                    window = _window(process.pid)
                    if window:
                        break
                time.sleep(.2)
            lines = log.read_text(encoding='utf-8', errors='replace').splitlines() if log.is_file() else []
            assert window, f'no main window within {timeout} s; start-up log: {lines}'
            yield process, window, capture, lines
        finally:
            _stop(process)


def assert_cpui_starts(command, output, *, env_extra=None, timeout=60):
    """Starts `command` with a fresh home in `output` and checks its main window.

    Returns what was seen: the start-up log's lines and the window's painted fraction."""
    from PIL import Image, ImageStat

    output = Path(output)
    with running_cpui(command, output, env_extra=env_extra, timeout=timeout) as (process, window, capture, lines):
        # The window may need a frame or two after it is mapped.
        time.sleep(2)
        image_path = output / 'cpui-main-window.png'
        subprocess.run([*capture, '-silent', '-window', window, str(image_path)], check=True, timeout=10)
        with Image.open(image_path) as image:
            rgb = image.convert('RGB')
            interior = rgb.crop((8, 8, rgb.width - 8, rgb.height - 8))
            histogram = interior.convert('L').histogram()
            report = {'size': list(rgb.size), 'painted_fraction': sum(histogram[8:]) / sum(histogram),
                      'variance': max(ImageStat.Stat(interior).var), 'startup_log': lines}
        (output / 'cpui-main-window.json').write_text(json.dumps(report, indent=2), encoding='utf-8')
        # The settings window has a dark but not black background, and text on it.
        assert report['painted_fraction'] > .98 and report['variance'] > 10, report
        assert process.poll() is None, 'the app exited after drawing its window'
        return report
