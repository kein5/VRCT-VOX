"""Exercise the real CPUI settings window on a private Xvfb display."""
import csv
import io
import json
import os
from pathlib import Path
import subprocess
import time

import pytest

from cpui_start import running_cpui

pytestmark = pytest.mark.skipif(
    os.environ.get('ASTAROT_TEST_CPUI_GUI') != '1' or not os.environ.get('ASTAROT_TEST_APP')
    or os.environ.get('ASTAROT_TEST_XVFB') != '1', reason='requires native_acceptance on private Xvfb',
)


def xdo(*args):
    subprocess.run(['xdotool', *map(str, args)], check=True, timeout=5)


def find_label(window, capture, path, label, *, size, row=None):
    """Wait for a rendered label and return its centre, relative to the client window."""
    from PIL import Image, ImageOps

    deadline = time.monotonic() + 15
    while True:
        subprocess.run([*capture, '-silent', '-window', window, path], check=True, timeout=10)
        with Image.open(path) as image:
            actual = image.size
            # Dark text at twice the size separates neighbouring words for Tesseract.
            data = io.BytesIO()
            ImageOps.invert(image.convert('L')).resize((image.width * 2, image.height * 2)).save(data, 'PNG')
        result = subprocess.run(['tesseract', 'stdin', 'stdout', '-l', 'eng', '--psm', '11', 'tsv'],
                                input=data.getvalue(), capture_output=True, check=True, timeout=10)
        words = list(csv.DictReader(io.StringIO(result.stdout.decode()), delimiter='\t', quoting=csv.QUOTE_NONE))
        for word in words:
            if word['text'] == label and size == actual:
                x, y, w, h = (int(word[k]) // 2 for k in ('left', 'top', 'width', 'height'))
                assert 0 < x < x + w < actual[0] and 0 < y < y + h < actual[1]
                if row is None or abs(y + h // 2 - row) < 8:
                    return x + w // 2, y + h // 2
        if time.monotonic() >= deadline:
            pytest.fail(f'{label} missing at {size}, got {actual} in {path}: {[w["text"] for w in words if w["text"]]}')
        time.sleep(.15)


def close_settings(process, window):
    # Xvfb has no window manager to translate Alt+F4. Send its normal close request.
    from Xlib import X, display, protocol

    server = display.Display()
    try:
        target = server.create_resource_object('window', int(window))
        target.send_event(protocol.event.ClientMessage(
            window=target, client_type=server.intern_atom('WM_PROTOCOLS'),
            data=(32, [server.intern_atom('WM_DELETE_WINDOW'), X.CurrentTime, 0, 0, 0])))
        server.sync()
    finally:
        server.close()
    assert process.wait(timeout=20) == 0


def test_small_settings_save_and_reopen(tmp_path):
    app = Path(os.environ['ASTAROT_TEST_APP'])
    config = tmp_path / 'home with spaces/.config/astarot/config.json'
    # No tray service: closing Settings must quit, even on a host with a tray.
    env = {'DBUS_SESSION_BUS_ADDRESS': 'unix:path=/nonexistent', 'WINIT_X11_SCALE_FACTOR': '1'}
    preset_row = None
    for first in (True, False):
        with running_cpui(app, tmp_path, env_extra=env) as (process, window, capture, _):
            def label(name, size, row=None):
                stage = 'reopened' if not first else 'initial' if row is None else 'saved'
                return find_label(window, capture, tmp_path / f'{name}-{stage}.png', name, size=size, row=row)

            def click(point):
                xdo('mousemove', '--window', window, *point, 'click', '1')

            xdo('windowfocus', window, 'windowsize', window, 900, 700)
            if first:
                click(label('Later', (900, 700)))
            click(label('Appearance', (900, 700)))
            xdo('windowsize', window, 640, 480)
            small = (640, 480)
            if first:
                _, preset_row = label('Plum', small)
                # The value on the left and the dropdown button on the right must both fit.
                click((small[0] - 45, preset_row))
                click(label('Midnight', small))
            # Check the closed picker, not the entry in the open menu.
            label('Midnight', small, row=preset_row)
            close_settings(process, window)
            assert json.loads(config.read_text(encoding='utf-8'))['THEME']['preset'] == 'midnight'
