"""Small W3C client for opt-in, actual Tauri acceptance (no IPC mocks).

Contract: https://v2.tauri.app/develop/tests/webdriver/manual-setup/
The caller supplies a built binary and owns its isolated config directory.
"""
import base64
import http.client
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import time


ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))
from tools.display_power_guard import check_displays_on as check_physical_displays  # noqa: E402


def check_displays_on():
    # CI explicitly creates Xvfb; no DRM connector/DPMS state exists there.
    # A live server and rendered screenshot are still mandatory.
    if os.environ.get('ASTAROT_TEST_XVFB') == '1':
        if not os.environ.get('DISPLAY'):
            raise RuntimeError('Xvfb acceptance requires DISPLAY')
        subprocess.run(['xdpyinfo'], check=True, capture_output=True, timeout=5)
        return {'Xvfb': 'On'}
    return check_physical_displays()


def matches_launched_app(executable, environment, launcher, *, appimage=False):
    expected = Path(launcher).resolve()
    if not appimage:
        return executable == str(expected)
    # An AppImage runtime executes a different ELF in its private mount/extract
    # directory. Match both launcher identity and exact payload within that root.
    return (environment.get('APPIMAGE') == str(expected)
            and bool(environment.get('APPDIR'))
            and executable == str(Path(environment['APPDIR']) / 'usr/bin/astarot'))


class NativeWebDriver:
    def __init__(self, output, env=None):
        self.output = output
        output.mkdir(parents=True, exist_ok=True)
        self.session = None
        self.failed = False
        self.extra_env = env or {}
        # The main window's handle, known once the settings window has been opened (#1236).
        self.main_handle = None

    def request(self, method, path, data=None):
        # urllib forces Connection: close. tauri-driver 2.1.0 forwards that
        # hop-local header into its pooled native-driver connection; this host
        # intermittently reset it during ordinary commands. Avoid that header
        # rather than retrying a command which might already have taken effect.
        conn = http.client.HTTPConnection(self.base.removeprefix("http://"), timeout=15)
        try:
            conn.request(method, path, body=None if data is None else json.dumps(data).encode(),
                         headers={"Content-Type": "application/json"})
            response = conn.getresponse()
            raw = response.read()
            if response.status >= 400:
                raise AssertionError(f"WebDriver {method} {path}: {raw.decode(errors='replace')}")
            return json.loads(raw)["value"]
        except (TimeoutError, http.client.HTTPException):
            self.failed = True
            raise
        finally:
            conn.close()

    def command(self, method, path, data=None):
        return self.request(method, f"/session/{self.session}{path}", data)

    def evaluate(self, script, *args):
        return self.command("POST", "/execute/sync", {"script": script, "args": list(args)})

    def element_command(self, element, action, data=None):
        key = "element-6066-11e4-a52e-4f735466cecf"
        assert element and key in element, f"missing UI element for {action}"
        # Setup fields sit in a section that starts folded. Unfold it the way a
        # user does, outermost first; a folded control is "not interactable".
        for _ in range(4):
            summary = self.evaluate(
                "let folded = null;"
                " for (let d = arguments[0].parentElement?.closest('details'); d; d = d.parentElement?.closest('details')) if (!d.open) folded = d;"
                " if (!folded || folded.querySelector(':scope > summary') === arguments[0]) return null;"
                " const summary = folded.querySelector(':scope > summary');"
                " summary.scrollIntoView({block:'center', inline:'center', behavior:'instant'}); return summary;", element)
            if not summary:
                break
            # As any control is pressed: a fold's summary can be covered too (see below).
            self.element_command(summary, "click")
        self.evaluate("const e = arguments[0].tagName === 'OPTION' ? arguments[0].parentElement : arguments[0]; e.scrollIntoView({block:'center', inline:'center', behavior:'instant'}); return true;", element)
        # Plain text typed into a field (no WebDriver key such as Tab or Enter)
        # must arrive whole; see _complete_typed.
        text = (data or {}).get("text") if action == "value" else None
        plain = bool(text) and not any('\ue000' <= c <= '\uf8ff' for c in text)
        before = self.evaluate("return typeof arguments[0].value === 'string' ? arguments[0].value : null", element) if plain else None
        deadline = time.monotonic() + 5
        while True:
            try:
                result = self.command("POST", f"/element/{element[key]}/{action}", data or {})
                if before is not None:
                    self._complete_typed(element, before + text, strict=False)
                return result
            except AssertionError as error:
                if action not in ("click", "clear", "value") or not any(code in str(error) for code in ('"element click intercepted"', '"element not interactable"')) or time.monotonic() >= deadline:
                    self._describe_blocked(element, action)
                    raise
                # A notice over the control: close it, as a user would. Startup
                # notices stay for ten seconds, longer than this retry.
                notice = self.evaluate(
                    "const e = arguments[0].tagName === 'OPTION' ? arguments[0].parentElement : arguments[0], r = e.getBoundingClientRect();"
                    " const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);"
                    " return top?.closest('.Toastify__toast')?.querySelector('button') ?? null;", element)
                if notice:
                    try:
                        self.command("POST", f"/element/{notice[key]}/click", {})
                    except AssertionError as notice_error:
                        if not any(code in str(notice_error) for code in ('"element not interactable"', '"element click intercepted"', '"stale element reference"')):
                            raise
                else:
                    self._move_pointer_aside()
                # The configuration drawer animates. Retry only interactions
                # WebDriver explicitly says were not delivered.
                time.sleep(.1)

    def _move_pointer_aside(self):
        """Rest the pointer at the window's right edge, as a user moves on from what they pointed at.

        What the pointer opens covers the page until it leaves: in a narrow window the settings
        menu widens over the start of the page while the pointer is on it (SidebarSection), and
        pressing one of its pages leaves the pointer there, over a fold's summary at the start of
        a row (#1266 ★5).
        """
        width, height = self.evaluate("return [innerWidth, innerHeight]")
        self.command("POST", "/actions", {"actions": [{
            "type": "pointer", "id": "mouse", "parameters": {"pointerType": "mouse"},
            "actions": [{"type": "pointerMove", "duration": 0, "origin": "viewport", "x": width - 2, "y": height // 2}],
        }]})

    def click(self, selector):
        element = self.command("POST", "/element", {"using": "css selector", "value": selector})
        return self.element_command(element, "click")

    def click_text(self, tag, text, within=None):
        # Main and the hidden configuration page can expose the same label.
        # Select the visible control, retaining native WebDriver hit testing.
        # `within`: a selector for the part of the page that holds it, where a page has the
        # same button twice (the RVC page's conversion and its input forwarding, #554).
        element = self.evaluate("const root = arguments[2] ? document.querySelector(arguments[2]) : document;"
                                " return root && [...root.querySelectorAll(arguments[0])].find(e => e.textContent.trim() === arguments[1] && getComputedStyle(e).visibility === 'visible' && e.getClientRects().length);",
                                tag, text, within)
        return self.element_command(element, "click")

    def control(self, label, within=None):
        """The form control named `label`: by its aria-label, inside a <label> that starts with the
        words, or named by a <label for> of its own, as a settings row (FormRow) names its field,
        a path field with its picker button among them (#1231)."""
        return self.evaluate("const root = arguments[1] ? document.querySelector(arguments[1]) : document;"
                             " if (!root) return null;"
                             " return [...root.querySelectorAll('input,select,textarea')].find(e => e.getAttribute('aria-label') === arguments[0])"
                             " || [...root.querySelectorAll('label')].find(e => e.firstChild?.textContent.trim() === arguments[0])?.querySelector('input,select,textarea')"
                             " || [...root.querySelectorAll('label[for]')].find(e => e.textContent.trim() === arguments[0] && e.control)?.control"
                             " || null;",
                             label, within)

    def fill(self, label, value):
        control = self.control(label)
        self.element_command(control, "clear")
        typed = value
        if self.evaluate('return arguments[0].tagName', control) == 'TEXTAREA':
            typed = value.replace('\n', '\ue007')  # WebDriver Enter; raw LF is ignored by WebKitGTK.
        self.element_command(control, "value", {"text": typed})
        self._complete_typed(control, value)

    def _describe_blocked(self, element, action):
        """Record why a control could not be used: what covers it and which dialog is open."""
        try:
            report = self.evaluate(
                "const e = arguments[0], r = e.getBoundingClientRect();"
                " const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);"
                " const name = n => n ? n.tagName + '.' + String(n.className?.baseVal ?? n.className).slice(0, 80) : null;"
                " return {target: name(e), rect: [r.left, r.top, r.width, r.height], disabled: !!e.disabled,"
                "  inert: !!e.closest('[inert]'), hidden: getComputedStyle(e).visibility, covered_by: name(top),"
                "  covered_text: (top?.textContent || '').slice(0, 200),"
                "  dialogs: [...document.querySelectorAll('dialog[open]')].map(d => d.textContent.slice(0, 300)),"
                "  body: document.body.innerText.slice(0, 4000)};", element)
            (self.output / f"blocked-{action}.json").write_text(json.dumps(report, ensure_ascii=False, indent=2))
        except Exception:
            pass  # the original WebDriver error is the one to report

    def _complete_typed(self, element, expected, strict=True):
        """Finish a text entry the native driver delivered wrongly.

        WebKitWebDriver types through the desktop keymap. It silently drops
        characters that have no key there (Japanese on a US layout: only the
        ASCII part arrives), and on some sessions it loses Shift, so a path
        such as "Model-Q8_0.gguf" arrives as "model-q8-0.gguf". Give React the
        whole value the way it hears any other input. A field that rewrites
        its input on purpose keeps its own value unless `strict`.
        """
        if self.evaluate("return arguments[0].value", element) == expected:
            return
        self.evaluate("const e = arguments[0];"
                      " const proto = e.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;"
                      " Object.getOwnPropertyDescriptor(proto, 'value').set.call(e, arguments[1]);"
                      " e.dispatchEvent(new Event('input', {bubbles: true})); return true;", element, expected)
        assert not strict or self.evaluate("return arguments[0].value", element) == expected, "the text did not reach the field"

    def select(self, label, value, within=None):
        option = self.evaluate("return [...arguments[0].options].find(e => e.value === arguments[1]);", self.control(label, within), value)
        self.element_command(option, "click")

    def set_switch(self, label, on=True):
        """Set a main-page switch as a user does: press it, then wait for the reported state.

        The engine declines a press made on a state that has just changed
        (tts_state_changed, right after a mute or a route change). The switch
        then stays where it was, and a user presses it again.
        """
        find = f"[...document.querySelectorAll('[role=switch]')].find(e => e.getAttribute('aria-label') === {json.dumps(label)})"
        # A user presses the switch's row, its label (#1200): the icon rail hides the switch itself.
        target = f"(({find}).closest('label') ?? {find})"
        want = "true" if on else "false"
        self.wait(f"const e = {find}; return !!e && !e.disabled && e.getAttribute('aria-disabled') !== 'true';")
        deadline = time.monotonic() + 20
        while True:
            state = self.evaluate(f"const e = {find}; return [e.getAttribute('aria-checked'), e.getAttribute('aria-busy')]")
            if state[0] == want and state[1] != "true":
                return
            if state[1] != "true":
                self.element_command(self.evaluate(f"return {target}"), "click")
            settle = time.monotonic() + 3
            while time.monotonic() < settle:
                if self.evaluate(f"return {find}.getAttribute('aria-checked')") == want:
                    break
                time.sleep(.1)
            assert time.monotonic() < deadline, f"the {label} switch did not turn {'on' if on else 'off'}; see {self.output}"

    def open_voice_page(self, tab, selector):
        self.wait("return innerWidth >= 500 && innerHeight >= 300")
        self.assert_rendered()
        if not self.in_settings():
            self.open_settings()
        if not self.evaluate(f"return document.querySelector({json.dumps(selector)}) !== null"):
            # The settings tab, not the main page's switch of the same name: since #1200 that switch
            # is a <button> too, and behind the settings it cannot be pressed. Wait until the tab is drawn.
            find = ("[...document.querySelectorAll('button[aria-label]:not([role=switch]), [role=button]')]"
                    f".find(e => e.getAttribute('aria-label') === {json.dumps(tab)} && e.getClientRects().length)")
            self.wait(f"return !!{find}")
            self.element_command(self.evaluate(f"return {find}"), "click")
        self.wait(f"return document.querySelector({json.dumps(selector)}) !== null")
        self.open_fold_around(selector)

    def open_fold_around(self, selector):
        """Open the page's 「詳細設定」 around a setting, as a user would (#554).

        What is set once sits in that fold. A closed <details> keeps it in the document, so the
        setting is found, but a control that has to be seen to be pressed (click_text) is not.
        """
        summary = self.evaluate("const fold = document.querySelector(arguments[0])?.closest('details[data-advanced]');"
                                " return fold && !fold.open ? fold.querySelector(':scope > summary') : null;", selector)
        if summary:
            self.element_command(summary, "click")
            self.wait(f"return document.querySelector({json.dumps(selector)}).closest('details[data-advanced]').open")

    def open_voice_settings(self):
        self.open_voice_page("Text to speech (TTS)", '[data-setting-id="tts_settings"] select')

    def open_route_settings(self):
        self.open_voice_page("Device", '[data-setting-id="voice_route"] select')

    def open_rvc_settings(self):
        self.open_voice_page("Voice changer (RVC)", '[data-setting-id="rvc_settings"] input')

    # Input forwarding: on the RVC page, in its 「詳細設定」 (#554). The page's conversion form has
    # the same input and buttons; pass FORWARDING as `within` to use the forwarding form's.
    FORWARDING = '[data-setting-id="direct_voice_settings"]'

    def open_original_voice_settings(self):
        self.open_voice_page("Voice changer (RVC)", f'{self.FORWARDING} select')

    def close_app(self):
        """Quit the way the tray menu's Quit does, and verify exit before driver cleanup.

        The window's close button only puts the app away in the tray; it keeps
        running (src-tauri/src/companion.rs). The tray menu's Quit sends
        companion-quit to the main window, which saves the settings and ends the
        app (CompanionController). A native tray menu cannot be pressed through
        WebDriver, so this sends that same event from the main window's page: the
        settings window may not send events (#1236).
        """
        if self.main_handle is not None:
            self.command("POST", "/window", {"handle": self.main_handle})
        self.evaluate("window.__TAURI_INTERNALS__.invoke('plugin:event|emit',"
                      " { event: 'companion-quit', payload: null }); return true;")
        self.app_process.wait(timeout=10)
        # The app has closed its own automation target; don't ask WebKit to close
        # it a second time. The owned driver group is still reaped by __exit__.
        self.session = None

    # The settings open in a window of their own (#1236), beside the main window. The driver
    # follows them there and back: commands go to the window that is current.
    def in_settings(self):
        return self.evaluate("return location.pathname.endsWith('/settings.html')")

    def window_showing(self, page):
        """The handle of the window whose page is `page` ("settings.html"), or None.

        The app has other windows too (Quick Chat, the VR panel, the tray's), so each is asked.
        It leaves the current window as it found it when there is none.
        """
        current = self.command("GET", "/window")
        for handle in self.command("GET", "/window/handles"):
            self.command("POST", "/window", {"handle": handle})
            try:
                if self.evaluate("return location.pathname").endswith("/" + page):
                    return handle
            except AssertionError:
                pass  # A window that went away between the listing and the switch.
        self.command("POST", "/window", {"handle": current})
        return None

    def closing_window(self, press):
        """Press something that closes the current window. The window may be gone before the
        press is answered; the driver then says it has no such window, which is what was asked."""
        try:
            press()
        except AssertionError as error:
            if '"no such window"' not in str(error):
                raise
        self.command("POST", "/window", {"handle": self.main_handle})

    def close_settings(self):
        """Close the settings as a user does, with the settings window's close button: it has no
        "Go back" (#1236). The driver then works in the main window again."""
        self.closing_window(lambda: self.click('button[data-window-close]'))
        self.wait("return document.querySelector('[data-main-page][data-showing=main]') !== null")
        deadline = time.monotonic() + 10
        while "settings.html" in self.window_pages():
            assert time.monotonic() < deadline, f"the settings window did not close; see {self.output}"
            time.sleep(.1)

    def window_pages(self):
        """The pages of the app's windows, the current window kept."""
        current = self.command("GET", "/window")
        pages = []
        for handle in self.command("GET", "/window/handles"):
            try:
                self.command("POST", "/window", {"handle": handle})
                pages.append(self.evaluate("return location.pathname").rsplit("/", 1)[-1])
            except AssertionError:
                pass
        self.command("POST", "/window", {"handle": current})
        return pages

    def open_settings(self):
        # A startup notice (toast, bottom left) covers this button until it
        # expires after ten seconds. These tests start with a non-local OSC
        # address, which always produces one. Wait as a user would.
        self.wait("const b = document.querySelector('[data-open-settings]'); if (!b) return false;"
                  " const r = b.getBoundingClientRect();"
                  " return b.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2));",
                  timeout=30)
        self.main_handle = self.command("GET", "/window")
        size = self.command("GET", "/window/rect")
        self.click('[data-open-settings]')
        deadline = time.monotonic() + 15
        while self.window_showing("settings.html") is None:
            assert time.monotonic() < deadline, f"the settings window did not open; see {self.output}"
            time.sleep(.2)
        # The size the test gave the main window: the settings window opens at its own place.
        self.command("POST", "/window/rect", {"width": size["width"], "height": size["height"]})
        # Usable once its settings came from the backend and the page is drawn.
        self.wait("return document.querySelector('[aria-current=page]') !== null", timeout=30)

    def assert_rendered(self):
        """Observe real frame delivery and a nonblank native WebDriver image."""
        from PIL import Image, ImageStat

        before = check_displays_on()
        self.evaluate("window.__vrctFrames = 0; function tick() { if (++window.__vrctFrames < 3) requestAnimationFrame(tick); } requestAnimationFrame(tick); return true;")
        try:
            self.wait("return window.__vrctFrames >= 3", timeout=5)
            screenshot = self.command("GET", "/screenshot")
        finally:
            # Report power loss separately from an application rendering failure.
            after = check_displays_on()
        path = self.output / "rendered.png"
        path.write_bytes(base64.b64decode(screenshot, validate=True))
        with Image.open(path) as shot:
            rgba = shot.convert("RGBA")
            alpha = rgba.getchannel("A").getextrema()
            variance = ImageStat.Stat(rgba.convert("RGB")).var
            report = {"size": list(shot.size), "alpha": alpha, "variance": variance,
                      "displays_before": before, "displays_after": after}
            (self.output / "rendered.json").write_text(json.dumps(report, indent=2))
            assert shot.width >= 500 and shot.height >= 300, report
            assert alpha[1] == 255 and max(variance) > 1, report
        return report

    def wait_main_ready(self, timeout=15):
        """Wait until the main window takes input.

        The main page is drawn before the engine is ready: locked (inert,
        aria-busy) with placeholders, and with the composer already there. It is
        ready once that page is no longer busy, which is also when the saved
        settings (send button, UI size, languages) have been applied."""
        return self.wait("const t = document.querySelector('textarea[data-message-input]');"
                         " return t !== null && t.closest('[aria-busy=true]') === null;", timeout=timeout)

    def wait(self, script, timeout=15):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            value = self.evaluate(script)
            if value:
                return value
            time.sleep(.1)
        body = self.evaluate("return document.body.innerText")
        (self.output / "failure-body.txt").write_text(body)
        raise AssertionError(f"UI condition not met: {script}; see {self.output}")

    def __enter__(self):
        check_displays_on()
        ports = []
        for _ in range(2):
            with socket.socket() as sock:
                sock.bind(("127.0.0.1", 0))
                ports.append(sock.getsockname()[1])
        self.base = f"http://127.0.0.1:{ports[0]}"
        env = dict(os.environ, VRCT_DEV_VENV=".venv_linux",
                   XDG_CONFIG_HOME=str(self.output / "config"),
                   XDG_DATA_HOME=str(self.output / "data"),
                   XDG_CACHE_HOME=str(self.output / "cache"),
                   HF_HOME=str(self.output / "hf"), HF_HUB_OFFLINE="1",
                   # A test run sends no usage events and is not asked the one-time notice.
                   TRANSFORMERS_OFFLINE="1", VRCT_TELEMETRY="off", **self.extra_env)
        # Release/AppImage tests must not attach to an installed instance.
        env.setdefault("VRCT_CONFIG_DIR", str(self.output / "config/vrct-vox"))
        self.log = (self.output / "driver.log").open("w")
        driver = os.environ.get("ASTAROT_TEST_DRIVER", str(ROOT / "tmp/voice-completion/tauri-driver/bin/tauri-driver"))
        self.process = subprocess.Popen(
            [driver, "--port", str(ports[0]), "--native-port", str(ports[1])],
            env=env, stdout=self.log, stderr=subprocess.STDOUT, start_new_session=True,
        )
        try:
            for _ in range(100):
                try:
                    self.request("GET", "/status")
                    break
                except OSError:
                    if self.process.poll() is not None:
                        raise RuntimeError("tauri-driver exited before startup")
                    time.sleep(.1)
            binary = os.environ["ASTAROT_TEST_APP"]
            result = self.request("POST", "/session", {"capabilities": {"alwaysMatch": {
                "browserName": "wry", "tauri:options": {"application": binary}}}})
            self.session = result["sessionId"]
            import psutil
            apps = []
            for child in psutil.Process(self.process.pid).children(recursive=True):
                try:
                    if matches_launched_app(child.exe(), child.environ(), binary,
                                            appimage=bool(os.environ.get('ASTAROT_TEST_APPIMAGE'))):
                        apps.append(child)
                except (psutil.NoSuchProcess, psutil.AccessDenied):
                    pass  # A transient helper may finish, or run with other credentials, during discovery.
            assert len(apps) == 1, "could not identify the owned Tauri process"
            self.app_process = apps[0]
            return self
        except BaseException:
            self.__exit__(None, None, None)
            raise

    def terminate_owned_processes(self):
        """Bound teardown by the owned tree, including children outliving driver."""
        import psutil

        try:
            leader = psutil.Process(self.process.pid)
            owned = [*leader.children(recursive=True), leader]
        except psutil.NoSuchProcess:
            owned = []

        def signal_group(value):
            try:
                os.killpg(self.process.pid, value)
            except ProcessLookupError:
                pass

        def living():
            # poll reaps our Popen child. Reparented zombies cannot execute or
            # hold audio endpoints and are reaped by their new parent.
            self.process.poll()
            active = []
            for process in owned:
                try:
                    if process.is_running() and process.status() != psutil.STATUS_ZOMBIE:
                        active.append(process)
                except psutil.NoSuchProcess:
                    pass
            return active

        signal_group(signal.SIGTERM)
        for process in owned:
            try:
                process.terminate()  # Also reaches descendants in another group.
            except psutil.NoSuchProcess:
                pass
        deadline = time.monotonic() + 5
        while living() and time.monotonic() < deadline:
            time.sleep(.05)
        # The leader may already be gone; that is not evidence its children are.
        signal_group(signal.SIGKILL)
        for process in living():
            try:
                process.kill()  # psutil checks PID reuse before signalling.
            except psutil.NoSuchProcess:
                pass
        self.process.wait(timeout=3)
        deadline = time.monotonic() + 3
        while living() and time.monotonic() < deadline:
            time.sleep(.05)
        assert not living(), "owned native process survived teardown"

    def __exit__(self, *args):
        try:
            if args and args[0] is not None and self.session and not self.failed:
                try:
                    (self.output / "failure-body.txt").write_text(self.evaluate("return document.body.innerText"))
                    self.assert_rendered()
                except Exception as error:
                    (self.output / "failure-capture-error.txt").write_text(repr(error))
            if self.session and not self.failed:
                try:
                    self.command("DELETE", "")
                except Exception as error:
                    (self.output / "cleanup-error.txt").write_text(repr(error))
                    if not args or args[0] is None:
                        raise
        finally:
            try:
                self.terminate_owned_processes()
            finally:
                self.log.close()
