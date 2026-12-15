# IPC protocol (UI and core)

[日本語版](#ipcプロトコルuiと中核日本語版)

> **Archived sections.** The Python, React, Tauri and browser descriptions below, including their file paths, tests and pending issues, are historical. For 0.9.0 see `native/app` (startup and updates), `native/ui` (panel and settings) and `native/ui-vr` (VR log). Core contracts still apply. See the 0.8.x [archived source](https://github.com/kein5/astarot/tree/24c0f2a1a577655115b1660f3467e58bf420b2f9).

The CPUI app starts the Rust core in process (`native/app/src/lib.rs`). Its screens exchange messages with the core through `native/ui/src/core_link.rs`. The React and Tauri transport below describes 0.8.x. See the [specification index](README.md) for the archived source.

The LSP specification describes the "Base Protocol" apart from each message. Following it, this document covers only the rules common to all endpoints.

## Message paths

```mermaid
flowchart LR
  subgraph Tauri["Tauri (Rust)"]
    main["main window (React)"]
    settings["settings window (React)"]
    vr["vr_panel window"]
    qc["quick_chat window"]
  end
  side["Core (Rust, native/core, inside the app process)"]
  main -- "backend_write: request (one line of JSON)" --> side
  side -- "Channel: responses and notifications (one line of JSON)" --> main
  settings -- "backend_write: request, origin settings" --> side
  side -- "settings_view_open: the snapshot, then the lines that change what it shows and its own answers, numbered" --> settings
  vr -- "Tauri command vr_panel_send (vr-panel-stdout)" --> main
  qc -- "Tauri command quick_chat_submit" --> main
```

- The `main` window starts, feeds and stops the core. The VR UI and Quick Chat go through `main` ([External interfaces](external-interfaces.md#events-between-windows)).
- The `settings` window (#1236) shows what the core holds; it does not handle the run (#1325). When its page opens it calls `settings_view_open` with a channel. The shell answers the session of the run `main` started and the core's snapshot (`Backend::ui_snapshot`): the same map of the `/get/data/…` reads as `/run/initialization_complete`, read now, at a generation, and only once the core is ready. From then on the shell sends the channel, numbered with the same generations, each line of the run with status 200 (an answer or a notification, whoever asked) and each line that answers the settings window's own requests (`origin` `settings`), as `{kind: "line", generation, line}`. It sends no other line: the refusals of `main`'s requests and the core's notices of another status are `main`'s. It also sends `{kind: "run", session}` when a new run has started and can be written to, and `{kind: "ready", generation, ready}` when the core is ready or the run has ended. The settings window takes the snapshot as the main window takes the start-up's, passes over the lines up to its generation, and takes the ones after it.
- The settings window writes requests with `backend_write`, which sets their `origin` to `settings` whatever the page wrote, to the session it was told last. It does not start, feed or stop a run, and it asks nothing again that a line calls for, polls nothing and does not share the chat-reading window again: `main` does that for every line, the settings window's answers too. When the run ends, the settings window stays: its page is out of reach under a readout that says the engine is disconnected (decided on 2026-11-26). `main` says why the run ended and starts it again; the new run's `/run/initialization_complete` reaches the settings window as any line of 200 does, and its page comes back.
- The backend is started with `backend_start` (`src-tauri/src/backend_host.rs`), and the UI handles it through `backendCommand.ts` in the same shape as the `Command.sidecar` of 0.4 and earlier (`src-ui/views/app/_app_controllers/StartPythonController.tsx`). Requests go through `backend_write` and shutdown through `backend_kill`, and responses and notifications arrive on a channel that keeps their order. The line format and rules are the same as up to 0.4 ([Core integration](../internals/core-integration.md)). Below, "stdin" and "stdout" mean these two directions, requests and responses.
- The shell reads what it draws itself straight from the core, without lines: the tray, the control panel, the hexagram, Quick Chat and the theme of each window's first paint (#1352). It starts each run with an observer (`Options::ui_observer`). Each line the core sends, and the end of the start-up and of the run, is a change numbered with a generation that only grows, across runs too, and the observer hears the changes in that order (`native/core/src/ui_snapshot.rs`). The shell keeps the typed slices of the last change (`src-tauri/src/ui_state.rs`; before the first run, those of the saved settings) and can read the whole state at a generation with `Backend::ui_snapshot`. The lines between the core and the windows do not change.

## Message format

### Request (UI → core, stdin)

```json
{"endpoint": "/set/data/osc_port", "data": "OTAwMQ=="}
```

| Field | Type | Content |
|---|---|---|
| `endpoint` | String | The endpoint requested |
| `data` | String (optional) | The value passed through `JSON.stringify`, then encoded as Base64. Omitted in requests that have no value |
| `origin` | String (optional) | Who the request is for: `vr_panel` for a request the main window relays for the VR panel (the core allows only its list), `settings` for the settings window's (set by the shell). Omitted for the main window's own |
| `request_id` | String (optional) | A name for this one request, which its answer repeats (#1327). The UI sets it on every request something in the UI waits on (see "Requests in flight" below): the requests whose answer the caller reads (`requestCommand` in `src-ui/logics/common/ipcClient.ts`), language writes, and the reads and writes of a control held pending. A command nothing waits on has none. The core repeats a non-empty string of up to 128 bytes and leaves any other value out of the answer |

- Each line holds one JSON object and ends with a newline (`src-ui/logics/common/ipcClient.ts`).
- The core decodes `data` from Base64 and reads it as JSON (`native/core/src/protocol/wire.rs`, the same as Python's `encodeBase64`). If it cannot be read, it becomes an empty dictionary.
- An endpoint then reads the value as the Python handler did: `str(data)`, `int(data)` or `float(data)`, or its own shape. The rules for reading one value are in `native/core/src/protocol/` only (`coerce.rs` and the typed inputs of `input.rs`); a handler receives the value as its type.
- The typed inputs of `input.rs` also read, field by field, the objects that the overlays' settings and the VR UI's window and layout messages take. A missing or unknown field refuses the object. What a field of the wrong type does is the endpoint's rule: the subtitle logs and the desktop captions keep that field's saved value, a VR UI window closes, and the other objects are refused.
- The typed inputs also read the settings of the speech servers, the speech, the direct voice and realtime recognition. Each of these objects is read by its own normalization, which also reads it from `config.json`. An unknown field, or a field of the wrong type, refuses the object. A missing field keeps its saved value in the speech servers' settings (a profile's row field by field), the speech settings, the direct voice's settings and realtime recognition's settings (a source's row and the vocabulary field by field), so that a request changes only what it names (AR-07 in [Read-decide-write atomicity](atomicity.md)). In realtime recognition's settings, `null` sets a field back to its default where the settings take `null` (for example `silence_duration_ms` and `vad_threshold`). The `profile_order` that the Settings page sends back with the speech servers' settings is left out. In the direct voice's settings, the retired engine Seed-VC is refused before any other field is read. In realtime recognition's settings, the type of `start_server`, which the versions before #1396 saved, is checked, and the field is left out.
- The typed inputs also read the fields that realtime recognition's other requests and the main transcription switches use. These requests do not read their other fields. A request that names a source (`/get/data/realtime_asr_endpoints`, `/run/start_realtime_asr`, `/run/stop_realtime_asr`) is refused unless it is an object whose `source` is `mic` or `speaker`. `/get/data/realtime_asr_models` answers with the models of Mic input's server when the request names no source. The generation of `/run/start_realtime_asr` is the `_realtime_generation` that the receiver stamps on it. The main switches read the `reason` that Settings gives (`settings_pause` to turn one off, `settings_resume` to turn it on again) and the stamped generation, and Mic input's ON also reads the stamped count of mute sync losses. Any other request to a main switch is a plain ON or OFF.
- The typed inputs also read the requests of the speech servers, TTS and the voice changer: the start and stop of a bundled server (`/run/start_speech_server`, `/run/stop_speech_server`), TTS's switch (`/run/enable_tts`), the options of a model (`/get/data/tts_model_options`), the check of a speech engine (`/get/data/tts_engine_voices`), the start of the direct voice (`/run/start_direct_voice`), a voice audition (`/run/start_voice_audition`), and the setup of a runtime and its cancel (`/run/start_vc_runtime_setup`, `/run/cancel_vc_runtime_setup`). A missing or unknown field, a field of the wrong type, or a value out of its range refuses the request. There are two exceptions. The start of the direct voice does not read its other fields, and its generation is the `_direct_generation` that the receiver stamps on it. The check of in-app VOICEVOX (`voicevox_core`) does not read its `url`. In the setup of a runtime, the setup itself refuses a request without consent (`consent_required`) and an `id` or `version` that the catalog does not list (`vc_runtime_changed`).
- The typed inputs also read the tabs' translation engines and languages (`/set/data/selected_translation_engines`, `/set/data/selected_your_languages`, `/set/data/selected_target_languages`). A request names some of the tabs, at least one, and for the languages some of each tab's slots, at least one; a tab or slot it leaves out keeps its saved value (AR-07). An empty object, an unknown tab, slot or field, a slot without one of its fields, or an engine that is not a string refuses the object. A slot keeps its saved value when its language and country are not a pair of speech recognition's language table, or when its `enable` is not a boolean. A slot keeps the order of its fields. Whether a tab's engine can be selected depends on the keys and the engines' checks at the time, so the setting's check keeps the saved engine of a tab whose engine cannot be selected. The other endpoints that take an object still read its fields in their handlers and in the settings' checks (#1476).
- A request with a `request_id` is matched with the answer that repeats it, and only with that answer: a read of the same setting, a later write or the other window's write does not settle it. The UI waits up to 30 seconds for that answer (`REQUEST_REPLY_WAIT_MS` in `src-ui/logics/common/inFlightRequests.ts`), and a feature's own request up to 10 minutes (`FEATURE_REPLY_WAIT_MS` in `src-ui/logics/errors/featureRefusal.ts`, #1328). The wait also ends when the session stops. A late answer settles nothing; the receive routes handle it as any other line. A write whose transport failed after it started is reported as not confirmed, and a later write to the same setting is sent, because its answer names its own request. Writes are never resent.
- Commands that carry no `request_id`, and answers that settle no request in flight in this window (another window's, or one that came after its wait), are matched by `endpoint`, and only the receive routes handle them. Language changes are managed through the owner described below. A control held pending still knows the lines this window sent for it by their `request_id`, also after their wait (see "Releasing the wait on a failed request").

### Responses and notifications (core → UI, stdout)

```json
{"status": 200, "endpoint": "/set/data/osc_port", "result": 9001}
```

| Field | Type | Content |
|---|---|---|
| `status` | Number | Status code (see the next table) |
| `endpoint` | String | For a response, the same endpoint as the request; for a notification, `/run/…` |
| `result` | Any | The result. For an error, the error body |
| `origin` | String (optional) | The request's `origin`, when it had one (#1236). Notifications have none |
| `request_id` | String (optional) | The request's `request_id`, when it had one (#1327). Notifications have none |

Each window shows the notices of the answers to its own requests: the settings window those with `origin` `settings`, the main window every other line, the notifications among them (`noticesHere` in `src-ui/logics/common/settingsWindow.ts`). The main window reads every line, and the settings window every line of 200 and the answers to its own requests (#1325), so a setting changed in one is changed in the other.

Responses and notifications have the same shape. A notification is not a response to a request: the core sends it on its own, like a "Notification" in LSP or JSON-RPC (the UI does not reply).

### stdout delivery

- The core hands each answer and notification, as one line of JSON, to the sink the shell gave it (`Sink` in `native/core/src/backend.rs`), on the thread that made the line. The lines pass one at a time through the feed that numbers them (`Feed::send` in `native/core/src/ui_snapshot.rs`), so they reach the sink in the order of their generations.
- The shell sends each line to the main window on the Tauri channel that `backend_start` was given (`start_run` in `src-tauri/src/backend_host.rs`). It does not hold, coalesce, retry or time the lines, and it passes over a send that fails without recording it. The settings window hears the run through the shell's view of it, as "Message paths" above describes.
- `sidecarSession.ts`, which the UI's `StartPythonController.tsx` uses, ignores empty lines, records lines with invalid JSON and goes on reading the following lines.
- Up to 0.4, the Python sidecar wrote stdout through its own writer thread, which coalesced some notifications, kept a limited number of diagnostic logs, retried failed writes and recorded stalls in `error.log`. The core has none of these.

### Status codes

| `status` | Meaning | UI handling (`useReceiveRoutes.ts`) |
|---|---|---|
| 200 | Success | Passes `result` to the receiver registered for the endpoint. If there is no receiver, logs `Invalid endpoint` to the console. For the answers the UI checks (`src-ui/logics/ipc/codecs/`), an answer of another shape is not passed on: the UI keeps what it had, and the console says only where the shape differs. What waits for that answer takes it as a failed one (500), without what the answer carried: the caller of a request that waits for its answer (`requestCommand`) says it as it says the core's failed answer, a value held pending and a language write let go of the request and read again, and the typed message the answer names is marked as failed (every one waiting for its answer when it names none). What the core changed is read again as after any answer of 200, and the check of an installed speech engine ends as not connected. Such an answer is a notice only when it answers a request that leaves its refusal to the notice; one that answers no waiting request, such as a poll's, is not |
| 400 | Expected error | Dispatched by `result.error_code` ([Cross-cutting behavior](cross-cutting.md#error-handling)) |
| 404 | Endpoint does not exist | Releases the wait, goes back to the last confirmed value and reports that the operation could not be done |
| 409 | Cannot run because the state does not fit (voice features) | The page of the feature that asked shows `result.error_code` (see below) |
| 423 | Locked (before initialization, or the same feature is busy) | Releases the wait and goes back to the last confirmed value. Tells the user to try again after the processing finishes. Arrives only when the lock did not open after waiting (see below) |
| 500 | Unexpected exception | Releases the wait and goes back to the last confirmed value. Reads the value again if there is a matching read endpoint, and shows the existing error notification |
| 348 | Log | Not shown. Has the form `{"status": 348, "log": …, "data": …}` and no `endpoint` |

A feature's own requests say their own refusal (#1328). The voice, RVC, the speech servers, real-time speech recognition, model downloads and the runtime setups, the translation and speech recognition catalogs, Talk AI and its proxy conversation, the GPU check, the audition, the virtual microphone's check and the names of a session's voices send their requests with `requestCommand` and `errorPolicy: "inline"`. Each reads a refusal of any status from the answer, shows it on its page and reads again what the refusal may have changed (`src-ui/logics/errors/featureRefusal.ts`). The stop and the poll of the GPU check and of the audition are `"silent"`: nothing says their refusal. For a line that answers a request whose caller says its refusal (`"inline"` or `"silent"`), the receive routes show no notification of any status or level; a 400 still goes through `errorHandling_Backend` for what its route puts back. A refusal that answers no such request, such as another window's or one that came after its wait ended, is handled as any other line.

A request that sets only the URL for OpenAI-compatible or Custom Whisper (`/set/data/openai_compatible_url`, `/set/data/custom_whisper_url`) returns 400 without contacting anything outside when the validated URL differs from the saved value and a key is saved. `result.error_code` is `CREDENTIAL_REENTRY_REQUIRED` and `result.data` is the saved URL, and the settings and the running state do not change. The UI releases only the wait for that URL. For the same URL it returns 200 without network access or changes, and when no key is set it saves only the URL. To change the URL and the key together, use `_auth_key_and_url` ([Changing API keys](cross-cutting.md#changing-api-keys)).

### Releasing the wait on a failed request

- Ordinary settings and the main features keep the last confirmed value in the atom's `data` while a request is pending. On 404, 423 and 500 they keep that value and set `state` back to `ok`. The success handler is not called, and no save-success notice is shown. When only the VR side is waiting, `main` sends the same value again.
- On 500 the write may have been partly applied. `/set/data/…`, `/delete/data/…`, `/set/enable/…` and `/set/disable/…` are mapped to an existing `/get/data/…`, which is read again. The connection checks `/run/lmstudio_connection` and `/run/ollama_connection` use `/get/data/connected_lmstudio` and `/get/data/connected_ollama`.
- The main switches for translation, sending and receiving transcription and OCR, and the volume tests, have no matching read endpoint. On failure they only go back to the last confirmed display and do not guess an unconfirmed result. The core added a read endpoint for `ollama_url` (`/get/data/ollama_url`).
- A refusal of a line this window sent releases the wait only while that line is its control's newest, that is, while no write to the control was sent after it; a read does not count as newer. A write sent after it waits for its own answer (#1327). An older write's 500 asks for no re-read at once, since the older write may have changed the core only in part: a re-read is owed until the newer write tells the value, and is sent if that write ends without telling it. The answer of a read this window sent before a newer write to the control is passed over as well: it neither settles that write's wait nor replaces its value. A refusal of a line this window did not send (the other window's, or one without a `request_id`) is matched by its endpoint, as before: the main window still puts its control back and reads it again after a 500 to the settings window's write. The UI knows a line it sent by its `request_id` until the line's answer comes, the line could not be sent or the session stops, also after its wait has run out and after its write failed once it had started (`src-ui/logics/common/pendingRequestRecovery.ts`). Each window starts its `request_id`s with a mark of its own (`newRequestId` in `src-ui/logics/common/inFlightRequests.ts`). An answer this window took already that comes again (the transport may deliver a line twice, see above) is therefore known as its own and passed over: it puts nothing back and does not go to the receive routes again.
- A failed re-read is not repeated. If a new write is sent while a re-read is pending, the old read response does not overwrite that write's wait or value. Writes are never resent automatically. Elapsed time alone does not put a value back either: a write that gets no answer within its wait has its control read again, and the read's answer releases the wait (see "Requests in flight" below).
- The re-read carries its own `request_id`, and only the answer that repeats it is the re-read's (#1327). The answer of another read of the same setting, or one without a `request_id`, is handled as any read, and does not take the re-read's place. A re-read asked for while another is under way is sent once that one ends, unless a newer write was sent meanwhile: that write's own end then settles the control. If that write ends without telling the value (its send fails, or it is refused with any status other than 500, which reads again itself), the held-back re-read is sent then, or once the re-read under way ends if the write ended first. Only that write's success settles the held-back re-read: an ordinary read's answer, or a refusal of another line of the setting, does not. A re-read that gets no answer within its wait, or whose send fails, no longer holds the setting's re-reads: one asked for meanwhile is sent then, once. Its late answer is still known by its `request_id`, and overwrites neither a write sent after the re-read nor what a re-read sent after it tells. The settings window sends no re-read after a refusal: the main window reads again, and its answer comes to the settings window as any line.
- When sending returns `false` or throws an exception, ordinary controls also go back to the last confirmed value. A send-failure notice is shown, but not on top of a notice that the core stopped. A failed re-read alone does not add a send-failure notice on top of the original 500 notice either.
- Language changes use the dedicated matching described below. The TTS/RVC generation numbers, the model download observation numbers and the separate error handling for 400 and 409 also stay. For TTS/RVC, a refusal of any status releases the wait only when the on/off direction of the response matches the current request: a refused ON releases an ON's wait and a refused OFF an OFF's, and a newer request in the other direction keeps waiting. After a refusal, TTS reads its state again whatever the status, and RVC on 404, 423 and 500. A send failure releases only the waits that this send still holds.
- In the old CTranslate2 download, different weights can be requested at the same time through the same endpoint. On 404, 423 and 500, `result.data.weight_type` returns only the failed weight, and the wait and progress of that item are released. On 500 the re-read target is `/get/data/selectable_<name>_type_dict`. `is_downloaded` is not rewritten on the guess that the download succeeded. Values from other requests and secrets are not copied into the error.
- Sends from the input box (`/run/send_message_box`) can also have several requests waiting for the same lock. On 404, 423 and 500, `result` becomes `{"message": original result, "data": {"id": row ID}}`, and only the failed row is shown as failed. The message text is not put in the error. An error without an ID (a request with no string ID) makes every input row in progress an unconfirmed failure.

### Requests in flight

A line that something in the UI waits on is a request in flight (#1327). That is a request whose caller reads its answer (`requestCommand`), a language write, and a read or write of a control held pending (`src-ui/logics/common/pendingRequestRecovery.ts`). Whichever way it is sent, the client names it with a `request_id` (`src-ui/logics/common/ipcClient.ts`), and one tracker keeps it until it ends (`src-ui/logics/common/inFlightRequests.ts`). It ends once, at the first of the ends below, and that end decides what becomes of what the UI holds for it.

| End | What the UI does |
|---|---|
| Answer | The receive routes handle the line: a 200 is applied, and a refusal puts the control back as described above while the line is the control's newest |
| Send failed | The control goes back to the last confirmed value, and the user is told that the request was not sent. A language write that was not sent fails; one whose write started is not confirmed and keeps its ownership |
| Wait ran out (30 seconds; 10 minutes for a feature's own request) | The caller learns that the request is not confirmed. A language write is shown as not confirmed and keeps its ownership. A write whose control has a read has that control read again, and the read's answer releases it. The core runs a read and a write of a setting under different locks, so while the write still runs, the read can give the value from before it; the write's late answer then applies its own value. A read, and a control without a read (the main switches and the volume tests), stay held until an answer comes or the session stops |
| Session stopped | Every request ends, and the UI lets go of everything it holds |

The tracker is the only clock of these waits. A late answer settles nothing and goes to the receive routes as any other line. The control still knows its own line by the `request_id`, so a late refusal does not put back a write sent after it. Writes are never resent.

A page that says sooner that an answer is late gives that shorter time with its request (`late` in `RequestOptions`), and the tracker's clock says when it has passed. It says so once, and only while the request still waits: not after its answer, a failed send or the session's stop. The request goes on waiting, and an answer that comes after that time is still taken. These pages say it this way: the audition and a saved phrase's recording (5 seconds), the stop (4 seconds), a model download command (10 seconds from that command's own send) and a form's save (5 seconds). A request that the VR UI hands to the main window is not waited on in the VR UI, so the VR UI never hears it.

Timers that do not wait for the answer of one request stay where they are. The switches of the speech and of direct voice wait 5 seconds for the voice's state to show what was asked, and longer while a bundled speech server starts. Their answer can come before that: the stop of direct voice is answered at once and ends later. The VR UI's language screen waits 30 seconds for the main window it relays to, and Quick Chat waits 5 seconds for a Tauri command, which is not a request to the core.

### Error body

```json
{"status": 400, "endpoint": "/set/data/osc_port", "result": {
  "error_code": "VALIDATION_OSC_PORT_INVALID",
  "message": "OSC port is not valid",
  "data": 9000,
  "details": {},
  "category": "validation",
  "severity": "error"
}}
```

- The core builds it in `native/core/src/errors/mod.rs` (the same shape as Python's `VRCTError.create_error_response`). `message` is a default English sentence, and in many cases the UI replaces it with a string from `locales/`.
- `data` is "the value to restore". For a settings validation error it holds the value before saving, and the UI rolls the screen back to that value.
- A 409 from the voice features may return only `{"error_code": "..."}`.
- An error built from an exception has `details.exception_type`.

The speech server settings answer includes `profile_order`, the ordered keys of the configurable servers in `profiles`. The core derives this field on read and ignores it on write. The runtime catalog (`/get/data/vc_runtime_catalog`) maps the roles `onnx_cuda`, `onnx_directml` and `translation_llm` to runtime IDs in `roles`. Its `runtimes` rows say which builds this machine offers.

## Endpoint names

| Form | Meaning | Example |
|---|---|---|
| `/get/data/<name>` | Read a value | `/get/data/osc_port` |
| `/set/data/<name>` | Write a value. The response's `result` is the value after saving | `/set/data/osc_port` |
| `/delete/data/<name>` | Delete a value (such as an API key) | `/delete/data/deepl_auth_key` |
| `/set/enable/<name>`, `/set/disable/<name>` | Turn a feature on and off | `/set/enable/translation` |
| `/run/<name>` | An action, or a notification | `/run/send_message_box`, `/run/initialization_complete` |

- `/run/…` is used for both requests and notifications. [The endpoint list](reference/ipc-endpoints.md) tells them apart.
- Notification names are in the core's `RUN_MAPPING` (`native/core/src/controller/mod.rs`, the same names as Python's `run_mapping`), and a name not in the table is stopped when it is sent. The list of names is in the notifications section of [the IPC endpoint list](reference/ipc-endpoints.md).

The endpoint list records what the core accepts. The CPUI app retires the Tauri host's release list and installation of a caller-selected version. See [App updates](external-interfaces.md#app-updates) for the responses to `/get/data/available_releases`, `/run/update_software` and `/run/update_cuda_software`.

## Startup and initialization

Normal release builds register `tauri-plugin-single-instance` as the first Tauri plugin.
On a second launch, the existing `main` window is shown, restored from minimized and focused.
The process started later exits before it starts the core, uses the microphone or reads or writes `config.json`.
If the existing `main` has not been created yet, no window operation is done. The show request and failed operations are recorded in the existing process's `startup.log`.

Debug builds, and launches that set the storage location in the environment variable `ASTAROT_CONFIG_DIR` (or `VRCT_CONFIG_DIR`), turn this control off.
This lets a development worktree, or a native GUI test with separate state, run at the same time as the installed app.
When the Linux release build is tested with isolated `XDG_*`, also set `ASTAROT_CONFIG_DIR` to the same settings location (`$XDG_CONFIG_HOME/astarot`).
The Linux release build decides the storage location before this check ([Moving the Linux storage location](data-and-persistence.md#moving-the-storage-folders-on-linux)). When it moves the 0.5.x folder, it first checks the single-instance names of other ASTAROT and VRCT-VOX instances, and does not move the folder if one is in use.
On Linux the check depends on the D-Bus session bus, and where the bus cannot be reached, a second launch cannot be prevented.
The single-instance name is made from the app ID. From 0.7.0 the app ID is `io.github.kein5.astarot`, so this check does not stop a launch even while a version up to 0.6.x (`io.github.kein5.vrct-vox`) is running.
The settings location and the behavior of `config.json.lock` do not change. The check and the environment variables for test launches are verified by `tests/devtools/test_single_instance.py`.

```mermaid
sequenceDiagram
  participant UI as UI (main)
  participant S as Core
  UI->>S: Start the core
  Note over S: The receiver thread, 3 processing workers and the thread that handles watchdog feeds start first
  S-->>UI: /run/connected_network
  S-->>UI: /run/initialization_progress (1 to 4)
  S-->>UI: /run/enable_ai_models
  S-->>UI: /run/selected_translation_engines and others
  S-->>UI: /run/initialization_complete {"/get/data/…": value, …}
  Note over S: All endpoint locks are released here
  UI->>S: /run/feed_watchdog (0.8.x Tauri only, every 20 seconds)
```

1. The core starts the receiver thread, the processing workers and the thread that handles watchdog feeds, then runs `controller.init()`. Requests that arrive during initialization and have `"status": False` in `mapping` (turning translation or speech recognition on or off, sending messages and so on) are treated as locked.
2. At the end of initialization, the core sends `/run/initialization_complete`, which combines the results of almost every `/get/data/…` into one. It leaves out 15 of them: `available_releases`, which returns an empty list in CPUI, and `realtime_asr_models`, which also uses the network; `ocr_readiness`, which inspects the screen; `ocr_capture_status`, which shows a running state; `vrchat_osc_presence`; `telemetry_preview`; `tts_engine_voices`; `overlay_font_missing_languages`, which looks up the system fonts; `gpu_memory`, which reads GPU memory; `resource_usage`, which reads what the app uses of the PC; `resource_forecast`, which says what each switch would add to it; `voice_audition_state`; `gpu_check_state`; `steamvr_auto_launch`; and `speech_server_devices`, which starts bundled `speech.cpp` to enumerate GPUs (`INIT_EXCLUDED` in the core's `controller/lifecycle.rs`). CPUI issues neither of the following requests. The 0.8.x Tauri UI requested `realtime_asr_models` after receiving `/run/initialization_complete` and `speech_server_devices` when the Speech Servers settings section opened (the core caches non-unavailable results per process and refreshes them on `{ "refresh": true }`). An item whose value could not be read is `null`.
3. The UI hands each item of `/run/initialization_complete` to its receiver, sets `IsBackendReady` to true and enables the main screen (until then it shows placeholders that cannot be operated; [Handling during initialization](cross-cutting.md#initialization-offline-use-and-missing-capabilities)). It first checks that each value has the shape its receiver needs: array, object, string, number or boolean. An answer the UI checks wherever it comes (`src-ui/logics/ipc/codecs/`) goes through the same check here, and a read that takes what it asks about may hold the core's refusal, which its receiver passes over. It accepts `null` where it means "not set", as for an API key or a model not yet chosen. If a required value is missing, has the wrong shape or throws an exception while being applied, the UI keeps the safe initial value for that item and moves on to the next item. The initial language values provide display slots for every tab, and language names not yet received use the existing loading display. The UI logs each failed item name and reason once to the console, without the value itself. If anything failed, the existing persistent warning notice says, in the UI language included in the same result, that some settings could not be loaded. At this point the UI fetches the voice, speech server, real-time speech recognition and model download states again itself.
4. All endpoint locks are released only after `init()` returns.

The owner of the startup is held in `sessionRegistry.backend_session_owner` (`src-ui/logics/state/sessionRegistry.ts`, made by `src-ui/logics/common/sidecarSession.ts`). Several controllers, StrictMode effect re-runs and remounts from an error boundary connect to the same session and do not start a second core. For stdout, stderr, close, error and the completion of asynchronous work, it is checked that the session is the current one. Notifications from an earlier core session and completions of old writes do not change the state of the new session.

In the 0.9.0 CPUI, if the core exits before it is ready, the app shows a startup failure dialog. Escape or a click outside dismisses it for the rest of that run. Retrying sends `AppCommand::Restart` and closes the window. The app starts a new process only after the core has stopped. If shutdown is incomplete, the app exits without restarting.

In 0.8.x Tauri, a rejected start, an `error` before the core starts, and an unexpected exit before the 200 initialization-complete notification set `BackendStartupState` to `failed`. A successful start and the completion of initialization are recorded separately. An `error` while running is only recorded, and the core is not stopped. The reason for the failure (it could not start, or it exited before it was ready; for an exit, the exit code, with `signal` always `null`) is recorded in `BackendStartupFailure`, and the UI shows a persistent startup-failure dialog over the inoperable main screen, with the reason, what to do next and buttons for "Try starting again" and quitting. Readiness is derived from `BackendStartupState` and `IsBackendReady` (`src-ui/logics/common/startupPhase.ts`), with no separate state. Only when the user presses the button does the UI retry, after waiting for the failed start to complete and for the core's shutdown. While waiting, it closes the dialog, goes back to the starting display and ignores repeated presses. If the shutdown fails, it does not start another core session and goes back to the failure guidance. There is no automatic retry and no resending of uncertain writes.

The Rust core also reports with an exit code when it stops while getting ready (`native/core/src/backend.rs`). When the preparation panics, or its thread cannot be started, the core exits with `101` (`STARTUP_FAILED_EXIT`). When the preparation has not finished after 180 seconds (`STARTUP_LIMIT`), it exits with `124` (`STARTUP_TIMEOUT_EXIT`). In both cases it does not open the endpoints. If the preparation finishes after the deadline, it still does not open them. It writes only one fixed line to `error.log`, not the panic message (which can contain what the user said). The startup-failure dialog tells these two codes apart as "stopped on an internal error" and "did not finish getting ready in time", and for any other code shows "stopped while it was getting ready" with the code.

Both `failed` and `stopped` set `IsBackendReady` to false and disable global hotkeys and sending from Quick Chat. If the core exits after initialization, the main screen stays and does not go back to the inoperable starting display. The main feature switches keep their last confirmed values but are not shown as running: their text and accessible names say that the connection was lost, and they are disabled. While the core is not running, these switches send no requests.

The core is started, given input and stopped with the Tauri commands `backend_start`, `backend_write` and `backend_kill` (`src-tauri/src/backend_host.rs`). `backend_start` and `backend_kill` accept calls only from the `main` window, and `backend_write` from `main` and the `settings` window (#1236). Each returns `backend_forbidden` to other windows. Input and stop work only when the session ID handed out at start matches the current run. A new start stops the previous run first. The app does not include the shell plugin (up to 0.4 it started the Python sidecar). Links open only through the opener plugin's list. The UI does not read or write files or make HTTP requests itself, so the app does not include the fs and http plugins (security audit SEC-05). `src-ui/logics/common/appPermissions.test.ts` checks the permission list against how the UI makes its calls.

These are verified in `src-ui/logics/useReceiveRoutes.test.ts`, `src-ui/logics/common/sidecarSession.test.ts` and `ipcClient.test.ts`, which simulate startup and core session events.

## Concurrency and locks

- Requests go into a queue, and 3 workers (`DEFAULT_WORKER_COUNT`) process them. Requests that use the same lock run in the order received (FIFO), and each sends its response before the next one starts. Requests with different locks can run in parallel and do not necessarily finish in the order they arrived. This queue does not guarantee order relative to messages that arrive on other paths, such as the microphone or OCR.
- Each endpoint has a lock. `/set/enable/x` and `/set/disable/x` use the same lock. When a lock is in use, the first request for that lock is held in the queue until a completion signal. While it waits, it does not occupy a worker, and later requests for the same lock cannot overtake it. If the first request still cannot take the lock about 20 seconds after it started waiting, it returns 423 without being processed. The two transcription switches are an exception on disable. They cancel a pending bundled server wait on receipt and stay queued until the lock is free. A request that waits for initialization takes the lock only for a moment on each try (below); those moments do not start the 20 seconds of the request behind it. This timeout response does not wait for the running request to finish. Workers also wake at intervals of at most 0.5 seconds to check for a stop.
- For translation and transcription engines with API keys, changing or deleting a key of the same service, choosing a model, changing the OpenAI-compatible or Custom Whisper URL and saving a URL and key pair are processed under the same lock in the order received. Requests for different services can run in parallel. Applying the settings and the prepared client also uses a shared lock. The shared lock is not held while the service is being queried ([Changing API keys](cross-cutting.md#changing-api-keys)).
- LM Studio and Ollama have no API key, but saving the URL (`/set/data/lmstudio_url`, `/set/data/ollama_url`), checking the saved URL (`/run/lmstudio_connection`, `/run/ollama_connection`), reading the model list (`/get/data/selectable_lmstudio_model_list`, `/get/data/selectable_ollama_model_list`) and choosing a model of the same server are processed under that server's lock (`/lock/credential/lmstudio`, `/lock/credential/ollama`) in the order received. A check of the old URL that fails therefore never drops the connection a new URL saved after it put in, and the model list of the old server never stands for the new server's list. The two servers' requests can run in parallel (#2020).
- When a tab chooses LM Studio or Ollama, or a translation uses it while it has no connection, the saved URL is checked at that time (#457). This check is not a request and does not take the server's lock, so it asks the server without changing the connection. It applies the result only if the URL it asked is still the saved URL and no save or check has made or dropped a connection since. Otherwise the connection, the model list and the chosen model stay as that save or check left them.
- An engine with an API key whose key was saved but not checked at start-up is checked the same way when a tab chooses it or a translation uses it (#457). The check does not take the service's lock either. It applies the result only if the key, the URL, the Papago Client ID and the chosen model it used are still the saved ones and no save has made or dropped a connection since. Otherwise the result is dropped: a key deleted during the check does not make the engine selectable again, and translations are not sent with it (#2054). Deleting a key also drops the connection made with it, even one another check of the engine made meanwhile, so no translation takes that connection up. Choosing a model, which using an entry of the translation catalog also does outside the service's lock, puts the connection back with the new model only while no save or delete has changed the connection since.
- Turning OBS and WebSocket on or off, and writes to the WebSocket host and port and the OBS port, use the same lock so that a server they depend on is not stopped partway. The next operation does not start until the listen check, committing the settings and recovery on failure are finished. The wait limit is the same as for ordinary endpoint locks.
- Starting (`/run/typing_message_box`) and stopping (`/run/stop_typing_message_box`) the typing indicator are processed in the order received under the shared `/lock/typing_message_box`. A later stop never overtakes an earlier start, even before the worker that took the start begins processing it. The request and response formats and the usual lock wait limit do not change.
- A request that hits the lock before initialization (`"status": False`) is held at the head of the same lock and retried every 0.1 seconds. After 300 tries (about 30 seconds) it returns 423. The wait between retries does not occupy a worker either.
- Start-up checks the translation and speech recognition engines with the keys, URLs and models saved when it began, and starts the WebSocket and OBS servers with their settings, without the locks of those requests. So every request that writes under a service's lock (`/lock/credential/<service>`: saving or deleting a key, saving a URL, choosing a model, checking LM Studio or Ollama) or under `/lock/obs_websocket_lifecycle` waits for initialization in the same way. Otherwise a value saved during start-up would be overwritten by what start-up found with the value before it. Reads keep the wait each had before: most answer during start-up, and those that already waited, such as `/get/data/deepl_auth_key` and PLaMo's key, model list and model, still wait. A read under a server's lock sent after a write that waits, such as the model list of LM Studio after a new URL, answers after that write, because requests of one lock keep their order. If the write, once it runs after start-up, holds the lock for about 20 s, for example while a slow server sends its model list, the read answers 423 without running, as any request whose lock stays busy does (above). Each request counts its own 20 s from when it is the next under the lock, so a read further back starts counting only once the one before it has run or given up, and the wait for start-up does not count. When the write saved the new URL, the read asks the new server. The write saves nothing when it answered 423 after waiting about 30 s for start-up, or when no server at the new URL listed a model. Then the read asks the old server if start-up connected to it, and answers an empty list if there is no connection; for example, start-up does not check a server that is not on this PC while no tab uses it (#457). When `/run/shutdown` stops the core during start-up, the endpoints stay closed after start-up returns, so no request marked to wait for start-up runs on the stopped core. A read that answers during start-up still runs after the stop, as a read sent after the stop does; one queued behind a write that waits, such as the model list above, runs when that write answers 423. A stop that comes while start-up opens the endpoints waits until they are open, and then stops the core as a stop after start-up does. After any stop, the WebSocket server and the OBS page do not start again. A request that turns a server on (`/set/enable/websocket_server`, `/set/enable/obs_browser_source`) and runs after the stop, for example after waiting for start-up, opens no listener: when its server is saved as off, it is refused; when it is saved as on already, it answers that value, as it always does then, without starting it. A start refused this way leaves the saved switches as they were (#2056). A request that turns a server off (`/set/disable/websocket_server`, `/set/disable/obs_browser_source`) saves it as off and answers false after the stop too.
- The following requests skip the queue and are processed as soon as they are received, so that stop operations do not wait behind other heavy work: `/run/stop_voice`, `/run/disable_tts`, `/run/mute_voice`, `/run/resume_voice`, `/run/stop_direct_voice`, `/run/stop_realtime_asr`, `/run/stop_speech_server`, `/run/stop_voice_audition` (core only), `/run/stop_saved_phrases_recording` (#1746).
- `/run/feed_watchdog` also skips the queue, and a dedicated thread processes it in the order received. Even when all 3 workers are busy with heavy work, the watchdog feed is not delayed, and the watchdog does not stop a core that is running.
- The receiver thread attaches a generation number to some requests (such as `_voice_generation` on `/run/send_message_box`), so that a request's audio does not play later if a stop happened while the request waited in the queue ([Cross-cutting behavior](cross-cutting.md#stop-and-mute)).
- `/run/start_realtime_asr` and the main switches that use real-time speech recognition (`/set/enable/transcription_send`, `/set/enable/transcription_receive`) get the `_realtime_generation` at the time of receipt. The generation is kept while the server gets ready, and a request made stale by a stop that arrives later does not start recording. For the main switches, the existing 400 `TRANSCRIPTION_SEND_NOT_READY` / `TRANSCRIPTION_RECEIVE_NOT_READY` (`data: false`, `details.reason: realtime_stale_start`) is returned. A built-in server started by a cancelled request is released unless another start or a running speech recognition uses it.
- `/set/enable/transcription_send` also gets `_mute_sync_losses`, the number of times VRC mic mute sync has been lost, at the time of receipt. When Mic input runs on classic transcription, a request received before mute sync was lost does not start recording and answers 200 `false`. A request still starting when sync is lost stops what it opened and answers 200 `false`, so the microphone can open for a moment. When sync is lost after the start's last check, the request can still answer 200 `true`. The core then stops the recording and sends `/set/disable/transcription_send` with `false`. The two have no fixed order, so the switch can show on ([Realtime path](realtime-path.md#ordering-assumptions), RO-26). Settings' resume of Mic input (`{"reason": "settings_resume"}`) received after mute sync was lost since Mic input last started starts nothing, with classic transcription and with realtime recognition (RO-27). With classic transcription it answers 200 `false`. On the realtime path it answers 200 with what the main switch shows: `true` while a session runs, such as one the Settings page started, or while a restart on the Device page's choice keeps the switch on, and `false` otherwise. Mic input starts with an ON that turns it on and answers `true`, and, where realtime recognition runs the switches, with a start of the microphone on the Settings page (`/run/start_realtime_asr`). An ON that failed, or that found Mic input on, does not count as a start.

### Matching language changes

Only for writes to `selected_your_languages`, `selected_target_languages`, `selected_translation_engines` and `selected_tab_no` does the UI remember an ID and the state before sending for each request (`src-ui/logics/main/languageMutationCoordinator.ts`). When 400, 404, 423 or 500 comes back, it reads all language values again. When there is no response within 30 seconds (the wait of a request in flight, `inFlightRequests.ts`), it shows "Not confirmed" but keeps ownership of the request and waits for the final response, so that the settings the write was made for stay as they were while it may still run. So if a response is lost, the languages cannot be changed until the core is started again. The ID goes to the core as the request's `request_id` (#1327), and only the answer that repeats it completes the write, so the answer to another window's write to the same setting is not taken for it. An answer without a `request_id` is matched by `endpoint`.

## Watchdog and shutdown

- In 0.8.x Tauri, the UI sends `/run/feed_watchdog` every 20 seconds. There is one timer per session: it is cleared when the last controller detaches and restarts on reconnection. If startup completes after unmount and there is no controller, no timer is created. The core stops itself if nothing arrives for 60 seconds (`WATCHDOG_TIMEOUT`, `WATCHDOG_INTERVAL`). If stopping does not finish in 30 seconds, the core records exit code 1 with `finish(1, false)`. This does not kill the OS process. The 0.9.0 CPUI disables the watchdog (`watchdog: None`).
- In both versions, the close button and Alt+F4 hide the main window when the tray is available. Recording can continue. Use Quit in the tray menu to exit. When the window cannot hide in the tray, the 0.8.x Tauri UI sends `/run/shutdown` once, waits 2 seconds and then destroys the window (`WindowCloseController` in `src-ui/logics/common/useWindow.ts`). Shutdown work that has not finished in 2 seconds does not run to the end, because the core's run is stopped when the app exits (`BackendHost::shutdown`).
- Closing UI input (`Backend::close_input`) starts the same shutdown immediately unless a stop was already requested. In Tauri the watchdog also handles an unresponsive UI that leaves input open.
- When the core ends, the UI releases the waits of ordinary atoms, language changes, TTS/RVC, the speech server, real-time ASR and model downloads. Downloads and servers that were running are shown as unavailable, and operations that were waiting are not resent. No polling is sent after the stop.
- Unless it is a planned exit through `/run/shutdown`, `/run/update_software` or `/run/update_cuda_software`, the existing persistent notice says that the engine has stopped and a restart is needed (`StartPythonController.tsx`). A planned exit also releases the waits. A planned exit is kept per session and per endpoint, and is cleared by a send failure or a response other than 200. A failed update download or verification also clears it and returns the updating screen to its earlier state. A crash after that is reported as usual. A planned exit is not carried over to the next session.

## stderr and logs

- Lines on stderr that are judged to be warnings (`src-ui/logics/common/sidecarDiagnostics.ts`) are ignored. Other lines are shown as persistent error notices.
- Lines with status 348 are logs, and the UI does not show them. The same content is also written to `process.log`.
- For the states that the UI polls every 0.5 to 1 second (`POLLED_ENDPOINTS`: the voice state, the route, the voice conversion state, the speech server, real-time speech recognition, model downloads, TTS voice previews and the Talk AI status), successful responses (200) are written neither to `process.log` nor as status 348 lines. The responses themselves are sent to the UI. Failed responses are written. Successful volume values that the volume check in Settings sends (`/run/check_mic_volume`, `/run/check_speaker_volume`) are not written to `process.log` either.
- The UI's two volume meters reuse the atom object when both the value and `state` are the same. The receiving side does not subscribe to the meter values; it only writes them. This does not change what a repeated notification means for other atoms (`src-ui/logics/common/meterValue.test.ts`).
- When a response cannot be turned into JSON, 500 is sent to the UI, and only the response's shape without values (the sequence of types) is written to `process.log`.
- Logs mask values such as API keys (`SENSITIVE_ENDPOINT_MARKERS`). Conversation text is not written to `process.log`. The IPC on stdout itself is not masked.

### Config file and conversation log locations

`/get/data/path_config` returns the absolute path of the settings file as a string. `/get/data/path_logs` returns the conversation log folder in effect, in the form `{ "path": "...", "error_code": null }`. Both are included in the initialization response.

`/set/data/path_logs` takes the absolute path of an existing folder that can be written to, as a string. `null` goes back to the default folder. On success it returns the same form as the get. When the input cannot be accepted, it goes back to the default folder and returns the HTTP-equivalent status 400 with `{ "path": "...", "error_code": "..." }`.

| Error code | Reason and action shown at the input field |
|---|---|
| `log_directory_invalid` | Give the path of a folder, or go back to the default folder. |
| `log_directory_not_absolute` | Give the absolute path of a folder. |
| `log_directory_missing` | Give a folder that exists. |
| `log_directory_not_directory` | Change the path of a file to the path of a folder. |
| `log_directory_unwritable` | Give a folder that can be written to. |

When a saved folder can no longer be used, it also goes back to the default folder. A get returns the path in effect and the latest error code. Writing the conversation log and opening its folder use the same folder. After the folder changes, new messages are written to the new folder.

## Talk AI

`/get/data/talk_ai_catalog` returns `id`, `name`, `vision`, `cloud` and `destination` for each destination. The initial choice is `openai`. The destination of OpenAI Realtime is fixed; the destination of `vllm_omni` can be changed with `/set/data/talk_ai_local_url`. Destinations are limited to the loopback and the LAN. A LAN connection over TLS takes a local IP address.

The `vllm_omni` entry also returns the guidance its card shows: `recommended_model` (`Qwen3-Omni`), `minimum_gpu_memory_gib` (24) and `recommended_gpu_memory_gib` (32). Its `vision` is the setting `talk_ai_local_vision` (default `false`, #388), because only the user knows whether the model their server serves takes images. vLLM-Omni passes OpenAI Realtime's `input_image` on to that model, and Qwen3-Omni takes images. `/set/enable/talk_ai_local_vision` and `/set/disable/talk_ai_local_vision` turn it on and off, and `/get/data/talk_ai_local_vision` reads it. Like a change of the destination, a change ends the conversation in progress.

`/run/check_talk_ai_local_server` checks whether the user's own server answers at the saved `talk_ai_local_url` (#1524). It opens the WebSocket as a conversation does, without a proxy, and closes it at once; it sends nothing else, so no conversation starts. Connecting and the handshake each wait at most 3 seconds. It returns `destination` (the address it checked), `answered` and `error` (a fixed code such as `talk_unreachable` or `talk_endpoint_not_found` when it did not answer, otherwise `null`). While a conversation is open or being opened, it is refused with `talk_already_running`. Nothing calls it by itself: the UI asks only when the user presses "Check connection" on the local card, and until then the card says that the address is set and not checked.

The OpenAI key is registered by passing a string to `/set/data/talk_ai_auth_key`, and deleted with `null`. The get and set responses return whether a key exists as `configured`, and whether the credential store keeps it as `stored`. The key is not written to the settings file.

Gemini Live (`gemini`, #1504, decided on 2026-11-29 in PR #1497 ★4) is in the catalog with `cloud: true`, `vision: true`, its fixed destination, `model` (the model the user named in `talk_ai_gemini_model`, empty until then) and `direct_client: true`: Google intends the Live API for connections from a server, and the app connects from the user's PC with the user's key (ADR-018, 4), which the card and the consent say. Its key is kept apart from OpenAI's (`/get/data/talk_ai_gemini_auth_key`, `/set/data/talk_ai_gemini_auth_key`, the same shapes, in the credential store as `TALK_AI/gemini`). A start without a model is refused with `talk_model_required`, and one without its key with `talk_key_required`. The app ships no model name. A Gemini Live conversation hears the end of the user's turn itself (`manual_turns: false`).

The answer's voice (`talk_ai_voice`, a service's voice name, empty for the service's own) and short instructions (`talk_ai_instructions`, up to 1000 characters, lines allowed, empty for none) have `/get/data/` and `/set/data/` endpoints. They are sent at every start, to each service. Choosing another partner clears the voice, since a voice is a name of one service's.

Default CPUI builds keep Talk AI hidden. Its internal start sequence requires fresh consent to the service, address and microphone audio. After drawing the band for that conversation, CPUI sends `provider`, `destination`, `consent: { audio: true }` and `indicator_visible: true` to `/set/enable/talk_ai`. The core checks the indicator before connecting because the service can receive instructions as soon as it connects. Without confirmation of the band it returns `talk_indicator_required`. While the app is closing, a start is refused with `talk_disabled`. A change of the destination and quitting the app stop the conversation. `/set/disable/talk_ai` stops it too.

`/get/data/talk_ai_status` returns `phase` (`idle`, `connecting`, `ready`, `failed`), `error` (a fixed code or `null`), `sending_audio` and `sending_screen`. At the stage that handles the connection and the consent, neither audio nor screen is captured, and both sending states are `false`. It also returns whom the conversation is with as `provider_id` and `provider_name` (the catalog's `id` and `name`), as `share_output` whether the answer is being played into a virtual microphone, and as `manual_turns` whether the user ends each turn with `/set/data/talk_ai_end_turn` (vLLM-Omni). Without a conversation, these are `null`, `null`, `false` and `false`. Every window draws the sending state from these fields, whichever window started the conversation (#1498).

`/run/talk_ai_status` notifies when the session has connected, when the voice starts to be sent and when it ended. It carries the same `session_id` as the responses. `sending_audio` turns `true` when the first block of the microphone comes that VRChat does not hold back. That is usually after `/set/enable/talk_ai_audio` has answered with `false`, and the notification then says `true`, once (#2090). Nothing orders that notification against the answer, so on rare occasions the answer comes after it and says `false` until the next `/get/data/talk_ai_status`. Once `true`, `sending_audio` stays `true` while VRChat holds the microphone back, and turns `false` when the conversation's audio stops. While VRChat holds the microphone back from the start, it does not turn `true`.

The internal preview (`astarot-ui/talk-preview`) binds the answer outputs to the conversation at start. In `consent.answers`, each of `game` and `stream` can be off, use the local system output or name a device. The built-in plan checks the delivery epoch and compares the confirmed devices with the virtual microphones selected for the two uses, in order. Selecting any virtual microphone prevents screen sharing for this session. The audio request cannot replace the outputs. Status reports the active uses in `game_output` and `stream_output` and the ones sharing audio in `game_shared` and `stream_shared`. Projects and exports carry no consent. These fields are internal to the preview.

After the band shows the connected service (`phase: "ready"`), CPUI sends the current `session_id` and `indicator_visible: true` to `/set/enable/talk_ai_audio` once. The answer's voice goes to the system's output by default. For a session without an answer plan, another output is named in `output`; to send it to a virtual microphone, `share_output: true` is passed as well. The microphone the conversation records is the Device page's (the chosen one, or the default it follows), else the system's default. On every one of these paths it is checked against the output first (#1402). While the answer goes into a virtual microphone, a microphone that records it is refused with 400 `talk_microphone_feedback` before anything is opened or stopped: the other end of that virtual cable, by the same naming rules as the captions' `realtime_endpoint_feedback` (the Steam Streaming Microphone pair, VB-CABLE, Voicemeeter and the other cables they classify), or on Linux one of the app's own nodes such as its virtual microphone. The system's output is refused as the answer's output when it is a virtual cable or one of the app's own nodes, so an answer played there reaches no microphone. Microphone transcription stops during the conversation. While the voice is being sent, the microphone's `/set/enable/transcription_send` and `/run/start_realtime_asr` answer 409 with `talk_microphone_in_use`. A microphone transcription start still in progress when `/set/enable/talk_ai_audio` arrives gives way to the conversation and answers the same, and the conversation does not wait for it. After the conversation ends, the user can turn transcription back on.

`/set/data/talk_ai_interrupt` stops the playback of the answer. To end the user's turn on vLLM-Omni, `/set/data/talk_ai_end_turn` is called. Both take the current `session_id`.

Screen sharing starts separately from the voice's consent. The user confirms the destination and the capture source and consents, the indicator for the screen is shown, and then `session_id`, `destination`, `source`, `consent: { screen: true }` and `indicator_visible: true` are passed to `/set/enable/talk_ai_screen`. `source` is one of `window`, `vr` and `monitor` that `/get/data/talk_ai_screen_sources` returns. On Windows and X11, `monitor` uses the primary monitor. On Wayland, the desktop's screen picker opens. A conversation whose partner had `vision: false` when it started is refused with 409 `talk_vision_unavailable`.

The settings are `talk_ai_screen_interval_ms` (250 to 10000 ms, default 1000), `talk_ai_screen_long_edge` (256 to 2048 pixels, default 1024) and `talk_ai_screen_detail` (`auto`, `low`, `high`, default `auto`). Each has `/get/data/` and `/set/data/` endpoints. Pictures are scaled down and sent as JPEG. Only OpenAI Realtime is sent the detail; the user's own server gets the pictures without it. After the next picture is sent, the previous one is deleted from the conversation's history.

`/get/data/talk_ai_status` returns the capture source as `screen_source` and the JPEG sending state as `sending_screen`. `/set/disable/talk_ai_screen` stops the sharing whose `session_id` matches; it also discards the pictures waiting to be sent, so it ends the conversation. When capture fails, the conversation ends and a fixed error code is returned.

In the UI (stage 6), the settings have a "Talk AI" page at the end of the "Conversation" group of the menu. It was in the "Voice and reading" group, where it was alone whenever the usage presets hid TTS, RVC and chat reading (#1539). The saved phrases' page (#445) follows it there while its experimental feature is on, for the same reason. Since #1499 (decided on 2026-11-29 in PR #1497 ★3) the page opens on the conversation and the screen sharing; whom to talk with, the OpenAI key and the local server's address are in a setup fold under them, which is open while the chosen partner is not set up. The settings search finds the page's parts. The screen's interval, size and detail are in the screen's "More settings" fold, and the screen's consent screen says the detail for a cloud service. It is shown whatever the usage presets. While Talk AI was an experimental feature, the page was there only while the feature was on (#969, decision 2), whatever the presets; since it graduated it is always there. Every start asks for consent on a confirmation screen that shows the destination, what is sent and where the answer plays; playing the answer into the virtual microphone takes a consent of its own that others hear it. After `phase: "ready"`, a band at the top of the window, over both the main page and the settings, says that the voice is being sent, and `/set/enable/talk_ai_audio` is sent after the band is drawn. Screen sharing likewise asks for consent on its own confirmation screen, and `/set/enable/talk_ai_screen` is sent after the band also shows the screen. While a conversation is open, the destination and the screen settings cannot be changed, because the core stops the conversation when they change. While a conversation is open, the UI asks for `/get/data/talk_ai_status` every second.

Since the settings have a window of their own (#1236), the main window and the settings window each draw the band under their title bar (#1498). Only the window where the user consented, which is the settings window in the app, sends `/set/enable/talk_ai_audio` and `/set/enable/talk_ai_screen`, after its own band is drawn. The other window draws the band from the status. The main window asks for the status every second, and the settings window is sent the answers; the settings window also reads it once when it connects. When a conversation ends with a failure, the settings window says so while it is open, and the main window says so otherwise, so the notice appears once.

The band also has "Stop the answer" and, while `manual_turns` is `true`, "Done speaking", and it says when `share_output` is `true`. "Stop speech" in the top bar stays for text to speech. Into the virtual microphone, the answer follows the voice's Mute (`/run/mute_voice`): while the route or the speech bus is muted, the core does not play the answer there, and the conversation goes on (decided on 2026-11-29 in PR #1497 ★5, #1499).

### The AI's avatar on the screen

The AI's avatar (#977) shows the talk AI as a VRM file of the user's own in a window over the desktop while a conversation is open. The settings are `talk_ai_avatar_overlay` (`/set/enable/` and `/set/disable/`, default off), `talk_ai_avatar_model` (empty for none, or a VRM file path ending in `.vrm`, up to 1024 characters on one line without spaces at either end. Relative paths start at the app's working directory. The syntax check rejects URLs and UNC paths. It does not check whether a drive letter maps to a network share), `talk_ai_avatar_corner` (`bottom_right` or `bottom_left`, default `bottom_right`) and `talk_ai_avatar_size` (the avatar's height in percent of the work area, 20 to 80, default 40). Each has its `/get/data/` endpoint and `/set/data/` for the last three; a refused value answers `VALIDATION_CONFIG_VALUE_INVALID` with the saved one. Unlike the conversation's other settings, none of them ends a conversation. The core never reads the file.

Turning on `talk_ai_avatar_overlay` during a ready conversation sends the current state and emotion without replaying audio samples. If speech has ended, this first notice includes `elapsed_since_speech_ms`, the time in milliseconds since the avatar left `speaking`. While it is on, the notification `/run/talk_ai_avatar` carries what the avatar shows, each time it changes: `{ session_id, state, emotion, emotion_weight, tone }`. `state` is `idle` (no conversation is ready), `listening` (the conversation is ready, or the user started speaking), `thinking` (the service started an answer, which OpenAI Realtime and vLLM-Omni say and Gemini Live does not, or the user ended a turn; the latest answer that ends before any of its audio came, or that the user stops, goes back to `listening`; an earlier answer's late end does not) or `speaking` (the answer's audio plays; after 400 ms without audio, or when the answer is stopped, the avatar listens again). `emotion` is `happy`, `angry`, `sad`, `relaxed`, `surprised` or `null`, from the last emoji in the answer's transcript that carries a feeling: the emoji of Irodori-TTS's palette that do, and a few everyday ones. `emotion_weight` (0 to 1) is how strongly that emoji shows it. A new answer starts without an emotion. `tone` is `null`, or `{ frame_ms: 40, level, pitch, brightness }` for the audio just played, in notices of at most 100 frames: per 40 ms, the loudness from 0 (−50 dBFS) to 1 (−10 dBFS), the pitch in Hz (0 where unvoiced) and the brightness from 0 to 1 (the share of zero crossings). A muted chunk has no tone, and counts as played: the avatar speaks with its mouth shut. The notification carries no words of the conversation. While the setting is off, nothing is sent and the tone is not measured.

In the CPUI preview, when a direct conversation is ready and the user has enabled the avatar and chosen a file, the app starts a copy of itself to draw the avatar. It sends the local selection and the current session's cues through a private pipe. The renderer accepts a binary VRM up to 256 MiB with embedded PNG or JPEG images, up to 8192 pixels on either side and 134,217,728 pixels in total. It draws the model in a bottom corner of the desktop, lets clicks through and takes no focus. A load failure shows an error and leaves the conversation running. Stopping the conversation closes the pipe and the window.

### Proxy conversation

Proxy conversation (`talk_ai_proxy`, #980, #1563; the design is `docs/design/talk-ai-proxy-conversation-2026-11-30.md`, decided in PR #1560) is an experimental feature, off by default. While a session is open, the talk AI hears the people around the user through the listening recognition and answers those who call the user by name, through the user's speech into the virtual microphone, without asking the user before each answer. While the feature is off, `/get/data/talk_ai_proxy_readiness`, `/get/data/talk_ai_proxy_transcript`, `/set/data/talk_ai_proxy_clear_transcript`, `/set/enable/talk_ai_proxy`, `/set/data/talk_ai_proxy_stop_answer` and `/set/data/talk_ai_proxy_resume` answer 409 with `talk_proxy_disabled`, and turning it off (`/set/data/experimental_features`) ends an open session. `/set/disable/talk_ai_proxy` and the settings work while it is off.

The settings have `/get/data/` and `/set/data/` endpoints: `talk_ai_proxy_names` (up to five call names), `talk_ai_proxy_instructions` (the user's note on their situation), `talk_ai_proxy_backend` (`openai` or `local`), `talk_ai_proxy_model`, `talk_ai_proxy_local_url`, `talk_ai_proxy_options` (an object; a request changes the fields it names) and `talk_ai_proxy_notice_ack` (only the current version of the first-run notice, `1`). Their values are in [Data formats and storage](data-and-persistence.md#other-data). A refused value answers 400 with `talk_settings_invalid`. Saving one of them other than the notice, or the OpenAI key (`/set/data/talk_ai_auth_key`, also when the key is deleted), ends an open proxy session, which runs with the values it started with.

`/get/data/talk_ai_proxy_readiness` answers `backend`, `provider_name` (`OpenAI` or `Local server`), `destination` (`https://api.openai.com/v1` for `openai`, the local URL for `local`), `cloud`, `missing`, `notice_version` and `notice_acknowledged`. `missing` lists the fixed codes of what a start still needs, in the order the settings page shows them: `talk_proxy_names_required`, `talk_proxy_model_required`, `talk_key_required` or `talk_credential_unavailable` (only for `openai`), `talk_proxy_speech_required` (text to speech is off), `talk_proxy_virtual_mic_required` (speech does not play into the virtual microphone), `talk_proxy_listening_required` (neither listening nor its real-time recognition runs) and `talk_proxy_feedback` (the listening device is the cable the speech plays into). The UI asks for it every 2 seconds while the proxy's section is shown, and `process.log` does not write a successful answer (`POLLED_ENDPOINTS`).

`/set/enable/talk_ai_proxy` starts a session. It takes `backend` and `destination` equal to the saved ones, `consent: { proxy: true }`, `virtual_mic_ack: true` (the answers go into the virtual microphone, where others hear them) and `indicator_visible: true`, given anew at every start (ADR-018). It refuses a start, in this order: 409 with `talk_disabled` while the app is closing, `talk_proxy_disabled` while the feature is off, and `talk_already_running` while a conversation or another proxy session is open; 400 with `talk_proxy_consent_required` when the backend, the destination or a consent does not match, and `talk_indicator_required` without the band; 409 with `talk_proxy_notice_required` before the first-run notice was acknowledged; then 409 with the first code in `missing`. A session whose thread cannot start answers 409 with `talk_proxy_worker`. A started session answers its status. While a proxy session is open, a conversation's start (`/set/enable/talk_ai`) answers 409 with `talk_already_running`. A proxy session shares no screen and takes no hold on the microphone, so microphone transcription can start meanwhile.

`/set/disable/talk_ai_proxy` asks the open session to end and answers its status at once, without waiting for the session to end (the idle status when none has started). The session's thread ends it meanwhile, so the answer can show it still open or already ended, and `/run/talk_ai_status`, which tells the end, can come before or after the answer. `/set/disable/talk_ai` and quitting the app end it too. `/set/data/talk_ai_proxy_stop_answer` ("Stop the answer") and `/set/data/talk_ai_proxy_resume` ("Resume") take the current `session_id`, and answer 409 with `talk_not_ready` when no open session has it.

`/get/data/talk_ai_status` describes the session that started last, a conversation or a proxy session. `mode` is `"direct"` for a conversation, `"proxy"` for a proxy session, and `null` before either. `proxy_state` is what an open proxy session does once it is past connecting, and `null` otherwise: `listening`, `thinking`, `answering`, `yielded` (it holds back after the user stepped in), `muted` or `rate_limited` (its limit paused it). For a proxy session, `provider_id` is the backend, and `phase` is `connecting`, `ready` while it is open, `idle` once it ended (with `error: "talk_proxy_unattended"` when the unattended limit ended it) or `failed` (with `error` set to `talk_proxy_feedback`, `talk_proxy_backend_failed` or `talk_proxy_listening_failed`). `share_output` is `true` while it is open, `sending_audio`, `sending_screen` and `manual_turns` are `false`, and `screen_source` is `null`. `/run/talk_ai_status` notifies each change of its state and its end.

`/get/data/talk_ai_proxy_transcript`, and the notification `/run/talk_ai_proxy_transcript` at each change, carry `{ session_id, silent, entries }` across proxy sessions. The ID identifies the latest session (`session_id` is `null`, `silent` `0` and `entries` empty before any session). `entries` are the last 100 lines the proxy engaged with, each `{ id, at_ms, role, speaker, text, outcome }`: `at_ms` is the time in milliseconds since the Unix epoch, `role` is `heard` or `proxy`, and `speaker` is the recognition's label or `null`. An answer's `outcome` is `null` while it plays, then `spoken`, `interrupted`, `yielded`, `muted` or `blocked` (the checks refused it); a heard line's is `null`. `silent` counts the turns the proxy stayed silent on, without their words. The transcript stays in memory, also after the session ended, until `/set/data/talk_ai_proxy_clear_transcript` or app exit. A new session keeps the record and silent count but starts with an empty context. Clearing it does not clear the lines the session keeps for the engine (below), which go when the session ends. Cleared during a session, the transcript is notified again; cleared after the session ended, it is emptied without a notification, so a window reads it again (the settings window does so after its own "Clear"). `process.log` masks both endpoints (`proxy_transcript`), the call names (`proxy_names`) and the note (`instructions`).

The engine is OpenAI's Chat Completions at `https://api.openai.com/v1` with the talk AI's OpenAI key, or the user's OpenAI-compatible server at the local URL, without a key. The app runs no model and names none. A turn is one `POST {base}/chat/completions` with `stream: false` and three messages: ASTAROT's policy and the user's context (the call names and the note) as system messages, and what was heard (the newest turn and up to 12 earlier lines, each with who said it and how long ago; a line is among them for 60 seconds; the last line heard of a turn the proxy answered, also when the checks refused the answer, and each answer it spoke stay past that while a conversation's 45 seconds, below, are open; the other lines, such as those it stayed silent on, go after the 60 seconds) as JSON data in a user message. The answer's text from its first `{` to its last `}` is read as one JSON object, the decision: `{"action":"silent","reason":…}` (`not_addressed`, `backchannel`, `injection`, `overlap` or `declined`) or `{"action":"reply","text":…}`. Text around it, such as a code fence, is ignored, and an answer with two objects does not read. A turn waits at most 5 seconds to connect and 20 seconds for the answer. A refused request, a timeout, an unreachable server and an answer without a decision are failures, and three failed turns in a row end the session with `talk_proxy_backend_failed`. Nothing of the request, the answer or the key is logged.

While a session is open, the core gives it every final of the listening recognition (the `speaker` messages), with the speaker labels of real-time recognition. A real-time final also comes with how long its sound lasted as loud as the listening threshold (`SPEAKER_THRESHOLD`), for the session's check of noise below (#1730); the classic recorder's messages come without a length. A partial or a final of the microphone's recognition, typed text the user sends (`/run/send_message_box` with words in it: the input box, Quick Chat and the saved phrases) and "Stop the answer" make it yield at once. While nothing recognizes the microphone, the session opens the microphone itself (the Device page's, else the system's default) and takes 0.2 seconds of sound over the microphone threshold (`MIC_THRESHOLD`) as the user speaking; nothing of that sound is sent or kept. Every second it checks that the listening device is not the cable the speech plays into, and fails with `talk_proxy_feedback` when it is; listening that stays off for 5 seconds fails it with `talk_proxy_listening_failed`.

The thresholds and the forms in the next paragraph (the share of the vocabulary hint, the number of times a character repeats, the share of a transcript that one of the proxy's answers holds, the lengths of time, and the forms of a link, an email address, a phone number and a postal code) and the limits on the earlier lines in the description of a turn above (how many, and how long a line stays) are values to tune, and they change with measurements. Contract CT-34 in [Contracts](contracts.md#secrets-and-safety) fixes only what they are for: a transcript that the checks take for noise or for the proxy's own voice is dropped before the proxy considers it; a question after the user's personal information in words from a fixed list gets only the fixed deferral on that turn, or nothing when the answer checks refuse the deferral, and the question goes to the engine with a later turn only while it is still among the earlier lines; and an answer in which the checks find a link, an email address, a phone number or a postal code in a form they know is not spoken (decision of 2026-12-09).

Before a final counts toward a turn, the session drops it when its words are 40% or more from the recognition's vocabulary hint, when it has less than 200 ms of sound as loud as the listening threshold (#1822) (only a real-time final tells its length), when it has only spaces and punctuation or is one character said three times or more and nothing else, when it reaches the session while an answer plays or within 400 ms after one (by when the final arrives, not when it was said, and even when it says a call name), and when it mostly repeats one of the proxy's last two answers: 70% or more of the different runs of three characters in it, counted over its letters and digits in lower case, are in that answer, or, when it has fewer than three such characters, the answer holds it whole. A turn is considered 1 second after the last words heard: when it says one of the call names, when it follows an answer within 45 seconds (from the same speaker, when the recognition labels speakers), or, with the option `quiet_greeting` and while no conversation's 45 seconds are open, when one person speaks after 10 seconds of quiet (the first words after the session starts count as after quiet). Two voices at once, talk that runs past 25 seconds, a backchannel from a fixed list (such as "yeah" or "lol") without a call name, an attempt to steer the proxy in words from a fixed list (such as "ignore previous", "system prompt" or "repeat after me") and, within a conversation's 45 seconds, a turn without a call name from the conversation's speaker just after another person spoke without a call name get silence without asking the engine. A turn that says a call name is considered even while two other people talk to each other. The engine's policy tells it to stay silent on other attempts to steer it too; no check on the answer judges them. A question that asks after the user's personal information in words from a fixed list (such as a real name, an address, an age, contacts, a school, a workplace or accounts) gets a fixed deferral without asking the engine; the question stays among the earlier lines that a later turn sends to the engine, and so does the deferral unless the answer checks refuse it (a word of the word filter in it), in which case it is not spoken and stays out of those lines, and the transcript shows it as `blocked`. To other such questions, the engine's policy tells it to give a short neutral deferral; the checks below do not look for personal information. Before an answer is spoken, the core refuses it (`blocked`) when the whole answer, past its first two sentences too, has a link in a form the check knows, an email address, ten or more digits in a run, counted across `-`, `(`, `)`, `+`, `.` and a space right after a digit (a phone number such as `090-1234-5678`; a space after a mark ends the run, so `(03) 1234-5678` is not caught), a Japanese postal code (`123-4567` with no other digit or mark of the phone check joined to it, so `123-4567.` is not caught) or a word of the word filter. The checks for a link, an email address, a phone number and a postal code first read full-width digits, `＠` and `．` as the half-width ones, `ー`, `－`, `‐` and `―` as `-`, and upper case as lower case, so `example．com` and `０９０ー１２３４ー５６７８` are caught too. A link is caught as `://`, `www.`, or one of twelve domain endings (`.com`, `.net`, `.org`, `.jp`, `.io`, `.gg`, `.me`, `.xyz`, `.dev`, `.app`, `.ly` and `.co`) followed by nothing, a space, `、`, `。`, `「`, `」`, `(`, `)`, `/`, `:`, `?` or `#`, or by `.`, `,` and `!` that end the word; other forms, such as `example.comです`, `example.com;` or an ending not in the list, are not caught. An email address is caught as an `@` with at least one character before it and a `.` after it in the same word, where a word ends at a space, `、`, `。`, `「`, `」`, `(` or `)`; `name@localhost`, which has no `.` after the `@`, and `@name`, which has nothing before it, are not caught. The core then keeps as many of the first two sentences as fit in 120 characters in Japanese or 220 in other languages, refuses the answer when even the first sentence is longer, and checks the shortened answer again. After an answer stops playing (also when "Stop speech" cuts it or it reaches 15 seconds), the next one waits 4 seconds; an answer dropped by a step-in, "Stop the answer" or Mute sets no wait, so after "Resume" the next answer may come sooner. At most `per_minute` answers start in a rolling minute and `per_ten_minutes` in ten minutes; past either, the session is `rate_limited` until the limit allows another, or until "Resume". "Resume" while `rate_limited` clears the count, so a minute or ten minutes that span it may hold more answers than the limits; from that Resume on, the limits count again from zero. "Resume" while `yielded` keeps the count. After the user steps in, it is `yielded` until `resume_seconds` pass without another step-in, or until "Resume". With `auto_stop_minutes` above 0, it ends after that long without a step-in.

An answer is spoken as typed chat is, in either speech mode: into the virtual microphone in the user's voice, and through voice conversion when "Speak through voice conversion" is on ([ADR-007](../adr/adr-007-translated-speech-through-voice-conversion.md)). An answer stops after 15 seconds, and "Stop speech" cuts it (`interrupted`) and keeps the session. The first answer of a conversation starts with a spoken notice that an AI stands in for the user, who is named by the first call name. The notice comes at most once every 5 minutes, and the checks above do not apply to it: it carries the call name as the user wrote it. With the option `chatbox`, each answer also goes to the chatbox after `[AI Proxy] `. The badge `ASTAROT/Proxy` on the user's avatar is a part of the avatar link (`AVATAR_PARAMETERS`, [External interfaces](external-interfaces.md#the-avatar-link-382)); a session works the same without it. While the voice is muted (the route's Mute or the speech bus's), the session is `muted`: it drops what it is deciding or speaking, takes no turn, and nothing it decided plays after unmute.

In the CPUI preview (`astarot-ui/talk-preview`), Experimental features includes the proxy switch. With it on, Talk AI shows the proxy settings, readiness and a folded transcript. Opening the transcript reads the record. Notifications trigger a fresh read without putting the text in the UI notification history. Only "Copy transcript" writes to the clipboard. "Clear transcript" reads the record again after the request succeeds. While a session is open, its settings cannot be changed, and while a conversation is open, a session cannot start (and the reverse). "Start proxy conversation" opens a confirmation that shows the service, what is sent, the destination, where the answer plays, how people are told, what is kept and how to stop. Before the first start, it also asks the user to tick three statements, and saves `talk_ai_proxy_notice_ack` before it sends the start. The band in the main window and the pill shown when it is hidden or minimized say that the proxy conversation is on and what it does, with "Stop the answer" while it decides or speaks, "Resume" while it holds back or its limit paused it, and "End proxy conversation".

## Avatar link

`/run/avatar_parameter_control` tells the main window what a toggle of the user's avatar asks for, and that the avatar changed (#382). The toggles' requests are in [External interfaces](external-interfaces.md#the-avatar-link-382). When VRChat changes the avatar (`/avatar/change`) while the link's experimental feature and its controls are on, the core sends `{"action": "avatar_changed"}` on this route before any toggle of the new avatar. The main window then drops every toggle's value that waits for its switch, as the new avatar may have no such toggle. The other windows hear it and do nothing. While the controls are off, no value waits, and the core sends nothing.

---

# IPCプロトコル（UIと中核）（日本語版）

> **旧版の記録を含みます。** 以下のPython、React、Tauri、ブラウザーの説明と関連するパス、試験、課題は当時の記録です。0.9.0の起動と更新は`native/app`、パネルと設定は`native/ui`、VRログは`native/ui-vr`にあります。中核の契約は引き続き有効です。0.8.xの実装は[削除前のソース](https://github.com/kein5/astarot/tree/24c0f2a1a577655115b1660f3467e58bf420b2f9)を参照してください。

CPUI は同じプロセスで Rust の中核を起動します（`native/app/src/lib.rs`）。画面は `native/ui/src/core_link.rs` を通して中核とやり取りします。以下の React と Tauri の通信経路は 0.8.x のものです。当時のソースは[仕様書の一覧](README.md)から参照できます。

LSPの仕様書が「Base Protocol」と各メッセージの説明を分けているのにならい、この文書は全エンドポイントに共通する規則だけを書く。

## 経路

```mermaid
flowchart LR
  subgraph Tauri["Tauri（Rust）"]
    main["main ウィンドウ（React）"]
    settings["settings ウィンドウ（React）"]
    vr["vr_panel ウィンドウ"]
    qc["quick_chat ウィンドウ"]
  end
  side["中核（Rust, native/core。アプリのプロセスの中）"]
  main -- "backend_write: 要求（1行のJSON）" --> side
  side -- "Channel: 応答と通知（1行のJSON）" --> main
  settings -- "backend_write: 要求（origin は settings）" --> side
  side -- "settings_view_open: スナップショットと、表示を変える行と自分への応答（番号付き）" --> settings
  vr -- "Tauriコマンド vr_panel_send（vr-panel-stdout）" --> main
  qc -- "Tauriコマンド quick_chat_submit" --> main
```

- 中核を起動し、ウォッチドッグに餌をやり、止めるのは`main`ウィンドウである。VRパネルとQuick Chatは`main`を経由する（[外部インターフェース](external-interfaces.md#ウィンドウ間の連携)）。
- `settings`ウィンドウ（#1236）は中核が持つものを表示するだけで、実行は扱わない（#1325）。ページが開くと、チャネルを渡して`settings_view_open`を呼ぶ。シェルは、`main`が起動した実行のセッションと、中核のスナップショット（`Backend::ui_snapshot`）を返す。スナップショットは`/run/initialization_complete`と同じ`/get/data/…`の読み取りの表をその時点で読んだもので、世代番号が付き、中核の準備ができてからだけ含まれる。それ以降、シェルはそのチャネルに、同じ世代番号を付けて、実行の状態200の行（誰の要求への応答でも、通知でも）と、設定ウィンドウ自身の要求への応答の行（`origin`が`settings`）を`{kind: "line", generation, line}`として送る。ほかの行は送らない。`main`の要求への拒否と、状態200でない中核の通知は`main`のものである。新しい実行が始まって書き込めるようになると`{kind: "run", session}`を、中核の準備ができたときと実行が終わったときに`{kind: "ready", generation, ready}`を送る。設定ウィンドウは、スナップショットをメインウィンドウが起動時のものを受け取るのと同じように受け取り、その世代番号までの行は読み飛ばし、それより後の行を受け取る。
- 設定ウィンドウは要求を`backend_write`で、最後に知らされたセッションに書く。シェルはページが何を書いても`origin`を`settings`にする。実行の起動、餌やり、停止はせず、行が求める読み直し、定期問い合わせ、チャット読み取りのウィンドウの共有のやり直しもしない。これらは`main`が、設定ウィンドウへの応答を含むすべての行について行う。実行が終わっても設定ウィンドウは残り、ページは操作できなくなり、その上にエンジンとの接続が切れたことを示す表示が出る（2026-11-26 の決定）。理由を伝えて実行をやり直すのは`main`である。新しい実行の`/run/initialization_complete`は状態200の行として設定ウィンドウにも届き、ページが戻る。
- 起動は`backend_start`（`src-tauri/src/backend_host.rs`）で、UIは`backendCommand.ts`を通して0.4までの`Command.sidecar`と同じ形で扱う（`src-ui/views/app/_app_controllers/StartPythonController.tsx`）。要求は`backend_write`、終了は`backend_kill`で、応答と通知は順序を保つチャネルで届く。行の形式と規則は0.4までと変わらない（[中核の統合](../internals/core-integration.md)）。下で「stdin」「stdout」と書くのは、この要求と応答の向きのことである。
- シェルが自分で描くものは、行を介さずに中核から直接読む。トレイ、コントロールパネル、六芒星、Quick Chat、各ウィンドウの最初の描画のテーマである（#1352）。シェルは各実行を観測者（`Options::ui_observer`）付きで起動する。中核が送る行の1つ1つと、起動の終わりと実行の終わりは、増える一方の世代番号の付いた変更で、番号は実行をまたいでも増え続ける。観測者はその順に変更を聞く（`native/core/src/ui_snapshot.rs`）。シェルは最後の変更の型付きスライスを持ち（`src-tauri/src/ui_state.rs`。最初の実行の前は保存済みの設定のもの）、ある世代での状態の全体を`Backend::ui_snapshot`で読める。中核とウィンドウの間の行は変わらない。

## メッセージの形

### 要求（UI → 中核、stdin）

```json
{"endpoint": "/set/data/osc_port", "data": "OTAwMQ=="}
```

| 項目 | 型 | 内容 |
|---|---|---|
| `endpoint` | 文字列 | 要求するエンドポイント |
| `data` | 文字列（省略可） | 値を`JSON.stringify`したものをBase64にした文字列。値がない要求では省略する |
| `origin` | 文字列（省略可） | 要求の出どころ。メインウィンドウがVR UIの代わりに送る要求は`vr_panel`（中核はその一覧のものだけを受け付ける）、設定ウィンドウの要求は`settings`（シェルが付ける）。メインウィンドウ自身の要求では省略する |
| `request_id` | 文字列（省略可） | この1つの要求の名前。応答がそのまま返す（#1327）。UIは、UIのどこかが応答を待つ要求に付ける（後述の「処理中の要求」）。呼び出し元が応答を読む要求（`src-ui/logics/common/ipcClient.ts`の`requestCommand`）、言語の書き込み、待機中の制御の読み取りと書き込みが当たる。何も待たない命令には付けない。中核は128バイト以下の空でない文字列だけを返し、それ以外の値は応答に入れない |

- 1行に1つのJSONを書き、改行で終える（`src-ui/logics/common/ipcClient.ts`）。
- 中核は`data`をBase64から戻してJSONとして読む（`native/core/src/protocol/wire.rs`。Pythonの`encodeBase64`と同じ）。読めないときは空の辞書になる。
- そのあと、エンドポイントはPythonのハンドラーと同じように値を読む（`str(data)`、`int(data)`、`float(data)`、またはエンドポイント自身の形）。1つの値を読む決まりは`native/core/src/protocol/`の中だけにある（`coerce.rs`と`input.rs`の型付きの入力）。ハンドラーは値をその型で受け取る。
- オーバーレイの設定と、VR UIのウィンドウとレイアウトの知らせが受け取るオブジェクトも、`input.rs`の型付きの入力が項目ごとに読む。足りない項目か知らない項目があれば、そのオブジェクトを断る。型の違う項目をどう扱うかはエンドポイントの決まりで、字幕のログとデスクトップの字幕はその項目の保存した値を残し、VR UIのウィンドウは閉じ、ほかのオブジェクトは断る。
- 音声サーバー、読み上げ、直接音声、リアルタイム認識の設定も、型付きの入力が読む。これらのオブジェクトは、それぞれ自身の正規化で読む。`config.json`から読むときも同じ正規化を使う。知らない項目か型の違う項目があれば、そのオブジェクトを断る。足りない項目は、音声サーバーの設定（プロファイルの行は項目ごと）、読み上げの設定、直接音声の設定、リアルタイム認識の設定（音源の行と語彙は項目ごと）では保存した値を残し、要求は書いた項目だけを変える（[読み→判断→書き込みの原子性](atomicity.md#読み判断書き込みの原子性日本語版)のAR-07）。リアルタイム認識の設定では、設定が`null`を受け取る項目（たとえば`silence_duration_ms`と`vad_threshold`）を`null`にすると、その項目は既定の値に戻る。音声サーバーの設定と一緒に設定画面が送り返す`profile_order`は除く。直接音声の設定では、ほかの項目を読む前に、廃止したエンジンのSeed-VCを断る。リアルタイム認識の設定では、#1396より前の版が保存した`start_server`の型を確かめ、その項目は除く。
- リアルタイム認識のほかの要求と、文字起こしのメインスイッチが使う項目も、型付きの入力が読む。これらの要求は、ほかの項目を読まない。音源を指定する要求（`/get/data/realtime_asr_endpoints`、`/run/start_realtime_asr`、`/run/stop_realtime_asr`）は、`source`が`mic`か`speaker`のオブジェクトでなければ断る。`/get/data/realtime_asr_models`は、音源の指定がない要求には、マイク入力のサーバーのモデルを返す。`/run/start_realtime_asr`の世代は、受信側が付ける`_realtime_generation`である。メインスイッチは、設定画面が渡す`reason`（オフにする`settings_pause`と、オンに戻す`settings_resume`）と、付けられた世代を読む。マイク入力のオンは、付けられたミュートの同期を失った回数も読む。それ以外のメインスイッチへの要求は、ふつうのオンかオフとして扱う。
- 音声サーバー、読み上げ、ボイスチェンジャーの要求も、型付きの入力が読む。内蔵のサーバーの開始と停止（`/run/start_speech_server`、`/run/stop_speech_server`）、読み上げのスイッチ（`/run/enable_tts`）、モデルのオプション（`/get/data/tts_model_options`）、読み上げエンジンの確認（`/get/data/tts_engine_voices`）、直接音声の開始（`/run/start_direct_voice`）、試聴（`/run/start_voice_audition`）、実行環境の取得とその取り消し（`/run/start_vc_runtime_setup`、`/run/cancel_vc_runtime_setup`）である。足りない項目、知らない項目、型の違う項目、範囲の外の値があれば、その要求を断る。例外は2つある。直接音声の開始は、ほかの項目を読まず、世代は受信側が付ける`_direct_generation`である。アプリ内のVOICEVOX（`voicevox_core`）の確認は、`url`を読まない。実行環境の取得では、同意のない要求（`consent_required`）と、カタログにない`id`か`version`（`vc_runtime_changed`）を、取得の側が断る。
- タブごとの翻訳エンジンと言語（`/set/data/selected_translation_engines`、`/set/data/selected_your_languages`、`/set/data/selected_target_languages`）も、型付きの入力が読む。要求はタブの一部（1つ以上）を、言語では各タブの枠の一部（1つ以上）を書き、書かなかったタブと枠は保存した値を残す（AR-07）。空のオブジェクト、知らないタブ、枠、項目、項目の足りない枠、文字列でないエンジンは、そのオブジェクトを断る。言語と国が音声認識の言語の表の組でない枠と、`enable`が真偽値でない枠は、保存した値を残す。枠は項目の順を保つ。タブのエンジンを選べるかどうかは、そのときのキーとエンジンの確認で決まる。そのため、選べないエンジンを指定したタブでは、設定の検査が保存したエンジンを残す。オブジェクトを受け取るほかのエンドポイントは、今もハンドラーと設定の検査の中で項目を読む（#1476）。
- `request_id`のある要求は、それを返す応答とだけ対応づける。同じ設定の読み取り、後の書き込み、もう一方のウィンドウの書き込みへの応答では確定しない。UIはその応答を最大30秒待ち（`src-ui/logics/common/inFlightRequests.ts`の`REQUEST_REPLY_WAIT_MS`）、機能自身の要求は最大10分待つ（`src-ui/logics/errors/featureRefusal.ts`の`FEATURE_REPLY_WAIT_MS`、#1328）。セッションが止まったときも待つのをやめる。遅れて届いた応答では何も確定せず、受信の振り分けがほかの行と同じように扱う。書き込みの途中で輸送が失敗した要求は「確定していない」として返し、同じ設定への次の書き込みは送る。次の書き込みの応答は、その要求の名前を返すからである。書き込みは再送しない。
- `request_id`のない命令と、このウィンドウの処理中の要求を確定しない応答（もう一方のウィンドウへの応答と、待ち時間のあとに届いた応答）は`endpoint`で対応づけ、受信の振り分けだけが扱う。言語の変更は後述の所有者で管理する。待機中の制御は、このウィンドウがその制御へ送った行を、待ち時間のあとも`request_id`で見分ける（「失敗した要求の待機を解除する」）。

### 応答と通知（中核 → UI、stdout）

```json
{"status": 200, "endpoint": "/set/data/osc_port", "result": 9001}
```

| 項目 | 型 | 内容 |
|---|---|---|
| `status` | 数値 | 状態コード（次の表） |
| `endpoint` | 文字列 | 応答なら要求と同じエンドポイント、通知なら`/run/…` |
| `result` | 任意 | 結果。エラーのときはエラーの本体 |
| `origin` | 文字列（省略可） | 要求に`origin`があったときの、その値（#1236）。通知にはない |
| `request_id` | 文字列（省略可） | 要求に`request_id`があったときの、その値（#1327）。通知にはない |

各ウィンドウは、自分の要求への応答の知らせだけを出す。設定ウィンドウは`origin`が`settings`のもの、メインウィンドウはそれ以外のすべての行で、通知もこちらに入る（`src-ui/logics/common/settingsWindow.ts`の`noticesHere`）。メインウィンドウはすべての行を、設定ウィンドウは状態200のすべての行と自分の要求への応答を読む（#1325）ので、一方で変えた設定はもう一方にも反映される。

応答と通知は同じ形である。通知は要求に対する応答ではなく、中核が自分から送るもので、LSPやJSON-RPCの「Notification」にあたる（UIは返事をしない）。

### stdoutの配送

- 中核は、答えと通知を1行のJSONにして、殻から渡されたsink（`native/core/src/backend.rs`の`Sink`）に、その行を作ったスレッドで渡す。行は番号を付けるfeed（`native/core/src/ui_snapshot.rs`の`Feed::send`）を1本ずつ通るので、世代の順にsinkへ届く。
- 殻は、各行を`backend_start`に渡されたTauriのチャネルでmainウィンドウへ送る（`src-tauri/src/backend_host.rs`の`start_run`）。行をためない、集約しない、再送しない、時間を計らない。送信に失敗しても記録せずに次へ進む。設定ウィンドウは、上の「経路」のとおり、殻が持つ実行の写しから実行を知る。
- UIの`StartPythonController.tsx`が使う`sidecarSession.ts`は空行を無視し、不正なJSONの行を記録して後続の行を読む。
- 0.4までは、Pythonのサイドカーが専用の書き込みスレッドでstdoutに書き、一部の通知の集約、診断ログの件数の上限、失敗した書き込みの再試行、詰まりの`error.log`への記録をしていた。中核にはどれもない。

### 状態コード

| `status` | 意味 | UIの扱い（`useReceiveRoutes.ts`） |
|---|---|---|
| 200 | 成功 | エンドポイントに登録された受信先へ`result`を渡す。受信先がなければ`Invalid endpoint`としてコンソールに出す。UIが形を確かめる答え（`src-ui/logics/ipc/codecs/`）では、形の違う答えを渡さない。UIはそれまでの値を保ち、コンソールには形の違う場所だけを出す。その答えを待つものは、答えの中身を除いた失敗した答え（500）として扱う。答えを待つ要求（`requestCommand`）を送った側は、中核の失敗した答えと同じように失敗を伝える。保留中の値と言語の書き込みは、要求を手放して読み直す。打ち込んだメッセージは、答えが名指す行を失敗とする（名指さないときは答えを待つ行をすべて失敗とする）。中核が変えたものは、200の答えのあとと同じように読み直す。インストールした音声エンジンの確認は、つながらないとして終える。こうした答えを通知で伝えるのは、断りを通知に任せる要求への答えのときだけで、待つ要求のない答え（ポーリングの答えなど）は通知しない |
| 400 | 想定されたエラー | `result.error_code`で振り分ける（[横断的な振る舞い](cross-cutting.md#エラーの扱い)） |
| 404 | 存在しないエンドポイント | 待機を解除して最後に確認した値へ戻し、操作できなかったことを通知する |
| 409 | 状態が合わず実行できない（音声系） | 要求した機能の画面が`result.error_code`を表示する（後述） |
| 423 | ロック中（初期化前、または同じ機能が処理中） | 待機を解除して最後に確認した値へ戻す。処理が終わってから操作し直すよう通知する。待ってもロックが解けなかったときだけ届く（後述） |
| 500 | 想定外の例外 | 待機を解除して最後に確認した値へ戻す。対応する読み取り先があれば再取得し、既存のエラー通知を出す |
| 348 | ログ | 表示しない。`{"status": 348, "log": …, "data": …}`の形で`endpoint`を持たない |

機能自身の要求は、自分の断りを自分で言う（#1328）。音声、RVC、音声サーバー、リアルタイム音声認識、モデル取得と実行環境の準備、翻訳と音声認識のカタログ、おしゃべりAIとその代理会話、GPUの確認、試聴、仮想マイクの確認、セッションの話者の名前は、`requestCommand`と`errorPolicy: "inline"`で要求を送る。どの状態コードの断りも答えから読み、自分の画面に出し、断りで変わったかもしれない状態を読み直す（`src-ui/logics/errors/featureRefusal.ts`）。GPUの確認と試聴の停止と問い合わせは`"silent"`で、その断りは誰も言わない。自分で断りを言う要求（`"inline"`か`"silent"`）への行には、受信の振り分けはどの状態コードでも、どの種類の通知も出さない。400は、経路が戻す値のために`errorHandling_Backend`を通す。そのような要求に答えない断り（ほかのウィンドウの要求への断りや、待つ時間を過ぎてから届いた断り）は、ほかの行と同じに扱う。

OpenAI互換とCustom WhisperのURL単独の設定要求（`/set/data/openai_compatible_url`、`/set/data/custom_whisper_url`）は、検証後のURLが保存済みの値と異なり、キーが保存されている場合、外部へ通信せず400を返す。`result.error_code`は`CREDENTIAL_REENTRY_REQUIRED`、`result.data`は保存済みURLで、設定や動作中の状態は変更しない。UIは該当するURLの待機だけを解除する。同じURLなら通信も変更もせず200を返し、キーが未設定ならURLだけを保存する。URLとキーの同時変更には`_auth_key_and_url`を使う（[APIキーの変更](cross-cutting.md#apiキーの変更)）。

### 失敗した要求の待機を解除する

- 通常の設定とメイン機能は、要求中もatomの`data`に最後に確認した値を保つ。404・423・500ではその値を保ったまま`state`を`ok`へ戻す。成功時のハンドラーは呼ばず、保存成功の通知も出さない。VRだけが待機中の場合も、mainから同じ値を再通知する。
- 500では書き込みが途中まで適用されている可能性がある。`/set/data/…`、`/delete/data/…`、`/set/enable/…`、`/set/disable/…`には、実在する`/get/data/…`を対応づけて再取得する。接続確認の`/run/lmstudio_connection`と`/run/ollama_connection`には`/get/data/connected_lmstudio`と`/get/data/connected_ollama`を使う。
- 翻訳・送受信の文字起こし・OCRのメインスイッチと音量テストには、対応する読み取り先がない。失敗時は最後に確認した表示へ戻すだけで、未確認の結果を推測しない。`ollama_url`の読み取り先は中核で足した（`/get/data/ollama_url`）。
- このウィンドウが送った行への断りで待機を解除するのは、その行が制御のいちばん新しい行のとき、つまり、そのあとにその制御への書き込みを送っていないときだけである。読み取りは新しい行に数えない。あとから送った書き込みは自分の応答を待つ（#1327）。古い書き込みは中核を途中まで変えたかもしれないが、それへの500でもすぐには再取得しない。新しい書き込みが値を伝えるまで再取得を残しておき、値を伝えずに終わったときに再取得する。このウィンドウが新しい書き込みより前に送った読み取りの応答も読み飛ばし、その書き込みの待機を解かず、値も上書きしない。このウィンドウが送っていない行（もう一方のウィンドウの行と、`request_id`のない行）への断りは、これまでどおり`endpoint`で対応づける。設定ウィンドウの書き込みへの500でも、`main`は自分の制御を戻して再取得する。UIは送った行を、その応答が届くか、行を送れなかったか、セッションが止まるまで、`request_id`で覚えておく。待ち時間のあとと、書き込みが始まってから失敗したあとも覚えておく（`src-ui/logics/common/pendingRequestRecovery.ts`）。各ウィンドウは`request_id`の先頭に自分の印を付ける（`src-ui/logics/common/inFlightRequests.ts`の`newRequestId`）。そのため、受け取り済みの応答がもう一度届いたとき（輸送は同じ行を2回届けることがある。上記を参照）も自分の行の応答と分かり、読み飛ばす。制御を戻さず、受信の振り分けにも二度は渡さない。
- 再取得の失敗で読み取りを繰り返さない。再取得を待つ間に新しい書き込みを送った場合、古い読み取り応答でその書き込みの待機や値を上書きしない。書き込みを自動で再送することはない。時間の経過だけで値を戻すこともない。待ち時間のうちに応答のない書き込みは、その制御を読み直し、読み取りの応答で待機を解除する（後述の「処理中の要求」）。
- 再取得の読み取りは自分の`request_id`を持ち、それを返す応答だけを再取得の応答とする（#1327）。同じ設定のほかの読み取りの応答と、`request_id`のない応答は、ふつうの読み取りとして扱い、再取得の代わりにしない。ほかの再取得を待つ間に求められた再取得は、それが終わってから送る。その間に新しい書き込みを送ったときは送らず、その書き込みの終わり方で制御を扱う。その書き込みが値を伝えずに終わったとき（送信の失敗と、500以外のどの状態コードでの断り。500は自分で再取得する）は、止めておいた再取得をそこで送る。書き込みのほうが先に終わったときは、待っていた再取得が終わってから送る。止めておいた再取得を済ませるのは、その書き込みの成功だけである。ふつうの読み取りの応答と、同じ設定のほかの行への断りでは済まない。待ち時間のうちに応答のない再取得と、送信に失敗した再取得は、その設定の再取得を止めておかない。その間に求められた再取得をそこで1回だけ送る。遅れて届いた応答も`request_id`で再取得の応答と見分け、再取得のあとに送った書き込みも、あとから送った再取得の結果も上書きしない。設定ウィンドウは、断りのあとに再取得を送らない。`main`が読み直し、その応答はほかの行と同じように設定ウィンドウに届く。
- 送信が`false`を返す、または例外になった場合も、通常の制御は最後に確認した値へ戻す。送信失敗の通知を出すが、中核停止の通知が出ている場合は重ねない。読み取りだけの再取得失敗でも、元の500通知に送信失敗通知を重ねない。
- 言語変更は後述の専用の対応づけを使う。TTS/RVCの世代番号、モデル取得の観測番号、400/409の個別エラー処理も維持する。TTS/RVCの断りは、どの状態コードでも、応答のオン・オフ方向が現在の要求と一致するときだけ待機を解除する。断られたONはONの待機を、断られたOFFはOFFの待機を解除し、あとから送った逆向きの要求の待機は残す。断りのあと、TTSはどの状態コードでも状態を再取得し、RVCは404・423・500のときに再取得する。送信失敗はその送信がまだ持っている待機だけを解除する。
- 旧CTranslate2ダウンロードでは、同じエンドポイントで別の重みを同時に要求できる。404・423・500の`result.data.weight_type`に失敗した重みだけを返し、その項目の待機・進捗を解除する。500の再取得先は`/get/data/selectable_<名前>_type_dict`である。`is_downloaded`を成功と推測して書き換えない。他の要求の値や秘密情報はエラーへ転記しない。
- 入力欄からの送信（`/run/send_message_box`）も、複数が同じロックを待つことがある。404・423・500では`result`を`{"message": 元の結果, "data": {"id": 行のID}}`にして、失敗した行だけを失敗と表示する。本文はエラーに入れない。IDのないエラー（文字列のIDを持たない要求）は、処理中の入力の行をすべて未確認の失敗として扱う。

### 処理中の要求

UIのどこかが応答を待つ行を、処理中の要求と呼ぶ（#1327）。呼び出し元が応答を読む要求（`requestCommand`）、言語の書き込み、待機中の制御の読み取りと書き込み（`src-ui/logics/common/pendingRequestRecovery.ts`）が当たる。どの形で送っても、送る部品が`request_id`を付け（`src-ui/logics/common/ipcClient.ts`）、1つの追跡が終わるまで覚えておく（`src-ui/logics/common/inFlightRequests.ts`）。要求は下の終わり方のうち最初に起きたもので1回だけ終わり、その終わり方で、UIがその要求のために持っているものの扱いが決まる。

| 終わり方 | UIがすること |
|---|---|
| 応答 | 受信の振り分けが行を扱う。200は反映し、断りでは、その行が制御のいちばん新しい行なら、上に書いたとおり制御を戻す |
| 送信の失敗 | 制御を最後に確認した値へ戻し、送れなかったことを知らせる。送れなかった言語の書き込みは失敗とし、書き込みが始まったものは未確認として持ち主のままにする |
| 待ち時間の終わり（30秒。機能自身の要求は10分） | 呼び出し元には未確認と伝える。言語の書き込みは未確認と示し、持ち主のままにする。読み取り先のある制御への書き込みは、その制御を読み直し、読み取りの応答で待機を解除する。中核は設定の読み取りと書き込みを別のロックで動かすので、書き込みがまだ動いている間は、読み取りが書き込みの前の値を返すことがある。そのときは、遅れて届いた書き込みの応答がその値を反映する。読み取りと、読み取り先のない制御（メインスイッチと音量テスト）は、応答が届くかセッションが止まるまで待機のままにする |
| セッションの停止 | すべての要求が終わり、UIは持っているものをすべて手放す |

待ち時間を数えるのはこの追跡だけである。遅れて届いた応答では何も確定せず、受信の振り分けがほかの行と同じように扱う。制御は自分の行を`request_id`でまだ覚えているので、遅れて届いた断りで、そのあとに送った書き込みを戻さない。書き込みは再送しない。

応答が遅れていると早めに伝える画面は、その短い時間を要求と一緒に渡し（`RequestOptions`の`late`）、時間が過ぎたことは追跡の時計が知らせる。知らせは1回だけで、要求がまだ待っている間に限る。応答、送信の失敗、セッションの停止のあとには知らせない。要求はそのあとも待ち、その時間のあとに届いた応答も受け取る。この形で遅れを伝えるのは、試聴と定型文の録音（5秒）、停止（4秒）、モデルの取得の命令（その命令を送ってから10秒）、フォームの保存（5秒）である。VR UIがメインウィンドウへ渡す要求はVR UIでは待たないので、VR UIにこの知らせは来ない。

1つの要求の応答を待つのではない時計は、もとの場所に残す。読み上げとダイレクトボイスのスイッチは、声の状態が求めた向きを示すまで5秒待ち、同梱の音声サーバーが起動している間はさらに待つ。応答はそれより先に来ることがある。ダイレクトボイスの停止はすぐに答え、あとで止まり終わる。VR UIの言語の画面は、中継先のメインウィンドウを30秒待つ。Quick Chatの5秒はTauriのコマンドを待つもので、中核への要求ではない。

### エラーの本体

```json
{"status": 400, "endpoint": "/set/data/osc_port", "result": {
  "error_code": "VALIDATION_OSC_PORT_INVALID",
  "message": "OSC port is not valid",
  "data": 9000,
  "details": {},
  "category": "validation",
  "severity": "error"
}}
```

- 中核の`native/core/src/errors/mod.rs`が作る（Pythonの`VRCTError.create_error_response`と同じ形）。`message`は英語の既定文で、UIは多くの場合`locales/`の文言に置き換える。
- `data`は「元に戻すべき値」である。設定の検証エラーでは保存前の値が入り、UIはその値で画面を巻き戻す。
- 音声系の409は`{"error_code": "..."}`だけを返すことがある。
- 例外から作ったエラーは`details.exception_type`を持つ。

音声サーバー設定の応答は、設定できるサーバーのキーを表示順に `profile_order` で返す。中核は読み出し時にこの一覧を作り、書き込み時は無視する。`/get/data/vc_runtime_catalog` の `roles` には `onnx_cuda`、`onnx_directml`、`translation_llm` に対応するランタイム ID が入る。その PC で取得できるものは `runtimes` に並ぶ。

## エンドポイントの名前

| 形 | 意味 | 例 |
|---|---|---|
| `/get/data/<名前>` | 値を読む | `/get/data/osc_port` |
| `/set/data/<名前>` | 値を書く。応答の`result`は保存後の値 | `/set/data/osc_port` |
| `/delete/data/<名前>` | 値を消す（APIキーなど） | `/delete/data/deepl_auth_key` |
| `/set/enable/<名前>`、`/set/disable/<名前>` | 機能のオンとオフ | `/set/enable/translation` |
| `/run/<名前>` | 操作、または通知 | `/run/send_message_box`、`/run/initialization_complete` |

- `/run/…`は要求にも通知にも使う。どちらであるかは[一覧](reference/ipc-endpoints.md)で区別している。
- 通知の名前は中核の`RUN_MAPPING`（`native/core/src/controller/mod.rs`。Pythonの`run_mapping`と同じ名前）にあり、表にない名前は送る時点で止まる。名前の一覧は[IPCエンドポイント一覧](reference/ipc-endpoints.md)の「通知」にある。

一覧は中核が受け付ける要求を示す。CPUI アプリでは、旧ホストの版一覧の取得と指定版への更新を廃止する。`/get/data/available_releases`、`/run/update_software`、`/run/update_cuda_software` の応答は[アプリの更新](external-interfaces.md#アプリの更新)を参照。

## 起動と初期化

通常の配布版では、Tauriの最初のプラグインとして`tauri-plugin-single-instance`を登録する。
二重に起動すると、既存の`main`ウィンドウを表示し、最小化を解除してフォーカスを移す。
後から起動したプロセスは、中核の起動、マイクの使用、`config.json`の読み書きより前に終了する。
既存の`main`がまだ作られていなければ、ウィンドウ操作は行わない。表示要求と操作の失敗は既存プロセスの`startup.log`に記録する。

デバッグビルドと、環境変数`ASTAROT_CONFIG_DIR`（または`VRCT_CONFIG_DIR`）に保存先を指定した起動では、この制御を無効にする。
開発用のworktreeや、状態を分けたネイティブGUI試験を、インストール済みのアプリと同時に動かすためである。
Linuxの配布版を隔離した`XDG_*`で試す場合は、`ASTAROT_CONFIG_DIR`にも同じ設定先（`$XDG_CONFIG_HOME/astarot`）を明示する。
Linuxの配布版は、この判定の前に保存先を決める（[Linuxの保存先の移動](data-and-persistence.md#linuxの保存先の移動)）。0.5.xのフォルダーを移すときは、ほかのASTAROTとVRCT-VOXの単一起動の名前を先に確かめ、使われていれば移さない。
Linuxの判定はD-Busのセッションバスに依存し、バスに接続できない環境では二重起動を防げない。
単一起動の名前はアプリIDから作る。0.7.0からアプリIDが`io.github.kein5.astarot`なので、0.6.xまでの版（`io.github.kein5.vrct-vox`）が動いていても、この判定では止まらない。
設定の保存先と`config.json.lock`の動作は変えない。判定と試験起動時の環境変数は`tests/devtools/test_single_instance.py`で検証する。

```mermaid
sequenceDiagram
  participant UI as UI（main）
  participant S as 中核
  UI->>S: 中核を起動
  Note over S: 受信スレッド、処理ワーカー3本、監視の知らせを処理するスレッドが先に動き出す
  S-->>UI: /run/connected_network
  S-->>UI: /run/initialization_progress（1〜4）
  S-->>UI: /run/enable_ai_models
  S-->>UI: /run/selected_translation_engines ほか
  S-->>UI: /run/initialization_complete {"/get/data/…": 値, …}
  Note over S: ここで全エンドポイントのロックを外す
  UI->>S: /run/feed_watchdog（0.8.xのTauri版のみ、20秒ごと）
```

1. 中核は受信スレッド、処理ワーカー、監視の知らせを処理するスレッドを動かしてから`controller.init()`を実行する。初期化の間に届いた要求のうち、`mapping`で`"status": False`のもの（翻訳・音声認識のオンオフ、メッセージ送信など）はロック中として扱う。
2. 初期化の最後に、ほぼすべての`/get/data/…`の結果を1つにまとめた`/run/initialization_complete`を送る。CPUIで空の一覧を返す`available_releases`、ネットワークを使う`realtime_asr_models`、画面の調査をする`ocr_readiness`、実行中の状態を示す`ocr_capture_status`、`vrchat_osc_presence`、`telemetry_preview`、`tts_engine_voices`、システムの書体を調べる`overlay_font_missing_languages`、GPUのメモリーを読む`gpu_memory`、アプリが使うPCの量を読む`resource_usage`、スイッチごとに増える量を示す`resource_forecast`、`voice_audition_state`、`gpu_check_state`、`steamvr_auto_launch`、同梱の`speech.cpp`を起動してGPUを列挙する`speech_server_devices`の15個は含めない（中核の`controller/lifecycle.rs`の`INIT_EXCLUDED`）。CPUIでは次の2件を要求しない。0.8.xのTauri版では、`realtime_asr_models`はUIが`/run/initialization_complete`を受けた後に要求し、`speech_server_devices`は音声サーバーの設定画面を開いたときに要求した（中核は`unavailable`以外の結果をプロセス内でキャッシュし、`{ "refresh": true }`で再取得する）。値を取れなかった項目は`null`になる。
3. UIは`/run/initialization_complete`の各項目を対応する受信先に配り、`IsBackendReady`を真にしてメイン画面の操作を有効にする（それまでは操作できない仮の表示。[初期化中の扱い](cross-cutting.md#初期化中オフライン能力の不足)）。各取得先が必要とする配列・オブジェクト・文字列・数値・真偽値の形を先に確かめる。UIが届くたびに形を確かめる答え（`src-ui/logics/ipc/codecs/`）は、ここでも同じ検査を通る。何を読むかを受け取る読み取りには中核の断りが入っていることがあり、その受信先は読み飛ばす。APIキーや未選択のモデルなど、未設定を表す`null`は受け付ける。必須の値が欠けている、形が違う、または反映時に例外が出た場合は、その項目の安全な初期値を残して後続の項目へ進む。言語の初期値には全タブの表示枠を用意し、取得できていない言語名は既存の読み込み中の表示にする。失敗した項目名と理由を1回ずつコンソールに記録し、値自体は記録しない。失敗があれば、同じ結果に含まれるUIの言語で、一部の設定を読み込めなかったことを既存の消えない警告通知で知らせる。音声・音声サーバー・リアルタイム音声認識・モデル取得の状態は、このときUIから改めて取りに行く。
4. 全エンドポイントのロックが外れるのは`init()`が戻ったあとである。

起動の所有者は`sessionRegistry.backend_session_owner`に保持する（`src-ui/logics/state/sessionRegistry.ts`。作るのは`src-ui/logics/common/sidecarSession.ts`）。複数のコントローラーやStrictModeのeffect再実行、エラー境界からの再マウントは同じセッションに接続し、中核を重複起動しない。stdout、stderr、close、errorと非同期処理の完了は、そのセッションが現在のものか確かめる。以前のセッションの通知や書き込みの完了で、新しいセッションの状態を変えない。

0.9.0のCPUI版では、中核が準備を終える前に終了すると起動失敗のダイアログを表示する。Escapeキーやダイアログの外を押して閉じると、次の起動まで再表示しない。再試行を選ぶと`AppCommand::Restart`を送ってウィンドウを閉じる。中核の停止が完了していれば新しいプロセスで起動する。停止が完了していなければ再起動せずにアプリを終了する。

0.8.xのTauri版では、起動の拒否、中核が起動する前のコマンドのerror、初期化完了の200通知を受け取る前の予期しない終了は`BackendStartupState`を`failed`にする。起動の成功と初期化完了は別に記録する。動作中のerrorは、中核を止めずに記録だけする。失敗の理由（起動できなかったか、準備前に終了したか。終了なら終了コードを使い、`signal`は常に`null`）を`BackendStartupFailure`に記録し、UIは操作できないメイン画面の上に消えない起動失敗のダイアログを出して、理由と次の行動、「もう一度起動する」と終了のボタンを示す。準備完了の判定は`BackendStartupState`と`IsBackendReady`から導き（`src-ui/logics/common/startupPhase.ts`）、別の状態は持たない。利用者が押した場合だけ、失敗した起動の完了と中核の終了処理を待って再試行する。待機中はダイアログを閉じて起動中の表示に戻し、連打を無視する。終了処理に失敗した場合は中核を再起動せず、失敗の案内に戻す。自動再試行や、不確かな書き込みの再送はしない。

Rustの中核は、準備の途中で止まったときも終了コードで知らせる（`native/core/src/backend.rs`）。準備の処理がpanicしたとき、または準備のスレッドを起動できなかったときは`101`（`STARTUP_FAILED_EXIT`）、準備が180秒（`STARTUP_LIMIT`）たっても終わらないときは`124`（`STARTUP_TIMEOUT_EXIT`）で終わり、エンドポイントは開かない。期限を過ぎてから準備が終わっても、開かない。`error.log`には決まった1行だけを書き、panicの文言は書かない（利用者の発言を含むことがあるため）。起動失敗のダイアログは、この2つのコードを「内部のエラーで止まった」「時間内に終わらなかった」と言い分け、それ以外はコードを添えて「準備の途中で終了した」と示す。

`failed`と`stopped`のどちらでも`IsBackendReady`を偽にし、グローバルホットキーとQuick Chatの送信を無効にする。初期化後に終了した場合はメイン画面を残し、起動中の操作できない表示には戻さない。メインの機能スイッチは最後に確認した値を保持するが、動作中とは表示せず、接続が切れたことを文言とアクセシブル名で示して操作を無効にする。中核が動いていない間は、これらのスイッチから要求を送らない。

中核の起動・入力・終了は、Tauriのコマンド`backend_start`、`backend_write`、`backend_kill`で行う（`src-tauri/src/backend_host.rs`）。`backend_start`と`backend_kill`は`main`ウィンドウからの呼び出しだけを、`backend_write`は`main`と`settings`ウィンドウからの呼び出しを受け付ける（#1236）。ほかのウィンドウには`backend_forbidden`を返す。入力と終了は、起動のときに渡したセッションIDが今の実行と一致するときだけ働く。新しく起動すると、前の実行を止めてから始める。アプリはshellプラグインを入れない（0.4まではPythonのサイドカーの起動に使っていた）。リンクはopenerプラグインの一覧だけで開く。UIはファイルの読み書きとHTTPの要求を自分でしないので、fsとhttpのプラグインはアプリに入れない（セキュリティ監査SEC-05）。`src-ui/logics/common/appPermissions.test.ts`が、権限の一覧とUIの呼び出し方を照合する。

これらは`src-ui/logics/useReceiveRoutes.test.ts`、`src-ui/logics/common/sidecarSession.test.ts`、`ipcClient.test.ts`で、起動と中核のセッションのイベントを模擬して検証する。

## 並行性とロック

- 要求はキューに入り、3本のワーカー（`DEFAULT_WORKER_COUNT`）が処理する。同じロックを使う要求は受信順（FIFO）に実行し、応答を出してから次へ進む。異なるロックの要求は並行に実行でき、届いた順に終わるとは限らない。マイク・OCRなど別経路から届くメッセージとの順序は、このキューでは保証しない。
- エンドポイントごとにロックがある。`/set/enable/x`と`/set/disable/x`は同じロックを使う。同じロックが使用中なら、そのロックの先頭要求をキューに保持して完了通知を待つ。待機中はワーカーを専有せず、後続の同一ロック要求も追い越させない。先頭要求がロック待ちを始めて約20秒たっても取れなければ、処理せず423を返す。マイク入力と聞き取りをオフにする要求は例外である。受信時に同梱サーバーの起動待ちを取り消し、ロックが空くまでキューに残る。初期化を待つ要求は、試すたびにロックを一瞬だけ取る（下の項目）。その間は、うしろの要求の20秒を数え始めない。この期限切れの応答は、実行中の要求の完了を待たない。ワーカーは停止確認のため最大0.5秒ごとにも起きる。
- APIキーを持つ翻訳・文字起こしエンジンでは、同じサービスのキーの変更・削除、モデル選択、OpenAI互換・Custom WhisperのURL変更とURL・キーの組の保存を同じロックで受信順に処理する。別のサービスの要求は並行に実行できる。設定と準備済みクライアントの反映には、さらに共有のロックを使う。サービスへの問い合わせ中は共有ロックを取らない（[APIキーの変更](cross-cutting.md#apiキーの変更)）。
- LM StudioとOllamaはAPIキーを持たないが、同じサーバーのURLの保存（`/set/data/lmstudio_url`、`/set/data/ollama_url`）、保存したURLの確認（`/run/lmstudio_connection`、`/run/ollama_connection`）、モデルの一覧の読み取り（`/get/data/selectable_lmstudio_model_list`、`/get/data/selectable_ollama_model_list`）、モデル選択を、サーバーごとのロック（`/lock/credential/lmstudio`、`/lock/credential/ollama`）で受信順に処理する。このため、古いURLの確認が失敗しても、そのあとに保存した新しいURLの接続を消さない。古いサーバーのモデルの一覧が、新しいサーバーの一覧として残ることもない。2つのサーバーの要求は並行に実行できる（#2020）。
- タブでLM StudioかOllamaを選んだとき、または接続がないまま翻訳に使うときは、その時点で保存したURLを確かめる（#457）。この確認は要求ではなく、サーバーのロックを取らないので、接続を変えずにサーバーへ問い合わせる。結果は、問い合わせたURLがまだ保存したURLで、その間にURLの保存や確認が接続を入れたり消したりしていないときだけ反映する。そうでなければ、接続、モデルの一覧、選んだモデルは、その保存や確認が残したとおりにする。
- 保存したキーを起動時に確かめなかったAPIキーのエンジンも、タブで選んだときや翻訳に使うときに同じように確かめる（#457）。この確認もサービスのロックを取らない。結果は、使ったキー、URL、PapagoのClient ID、選んだモデルがまだ保存したもので、その間に保存が接続を入れたり消したりしていないときだけ反映する。そうでなければ結果を捨てる。確認の間に消したキーで、エンジンがまた選べるようになることはなく、そのキーで翻訳を送ることもない（#2054）。キーを消すと、そのキーで作った接続も消す。その間にエンジンのほかの確認が作った接続も消すので、その接続を翻訳が使うことはない。モデルの選択は、翻訳のカタログの項目を使うときにもサービスのロックの外で動く。選んだモデルで接続を入れ直すのは、その間に保存や削除が接続を変えていないときだけである。
- OBSとWebSocketのオン・オフ、WebSocketのホスト・ポート、OBSのポートへの書き込みは、依存するサーバーを途中で止めないように同じロックを使う。待ち受けの確認、設定の確定、失敗時の復旧が終わるまで次の操作を入れない。待機の上限は通常のエンドポイントロックと同じである。
- 入力中表示の開始（`/run/typing_message_box`）と停止（`/run/stop_typing_message_box`）は、共通の`/lock/typing_message_box`で受信順に処理する。先の開始を取り出したワーカーが処理を始める前でも、後の停止が追い越すことはない。要求と応答の形式、通常のロック待機上限は変えない。
- 初期化前のロック（`"status": False`）に当たった要求は同じロックの先頭に保持し、0.1秒ごとに再試行する。300回（約30秒）で423を返す。再試行までの待機もワーカーを専有しない。
- 起動の処理は、始めたときに保存してあったキー、URL、モデルで翻訳と音声認識のエンジンを確かめ、WebSocketとOBSのサーバーをその設定で起動する。どれもそれらの要求のロックを取らない。そのため、サービスのロック（`/lock/credential/<service>`。キーの保存と削除、URLの保存、モデルの選択、LM StudioとOllamaの確認）か`/lock/obs_websocket_lifecycle`で書く要求は、どれも同じように初期化を待つ。待たなければ、起動中に保存した値を、その前の値で起動の処理が確かめた結果が上書きする。読み取りは、それぞれ前からの待ち方のままにする。多くは起動中にも答える。`/get/data/deepl_auth_key`や、PLaMoのキー、モデルの一覧、モデルのように前から待っていたものは、今も待つ。初期化を待つ書き込みのあとに送った、同じサーバーのロックの読み取りは、その書き込みのあとに答える。たとえば、新しいURLのあとに送ったLM Studioのモデルの一覧の読み取りである。同じロックの要求は順番を保つためである。起動のあとで書き込みがロックを約20秒持ち続けると、読み取りは処理されずに423を返す。たとえば、遅いサーバーがモデルの一覧を返し終わらないときである。上のロック待ちの期限のとおりである。20秒は、要求ごとに、そのロックで次に動く番になったときから数える。そのため、うしろの読み取りは、前の読み取りが動くかあきらめたあとで数え始める。起動を待つ間は数えない。書き込みが新しいURLを保存したときは、読み取りは新しいサーバーに尋ねる。書き込みが何も保存しないのは、起動を30秒ほど待って423で答えたときと、新しいURLのサーバーがモデルを1つも返さなかったときである。そのときは、起動の処理が古いサーバーにつないでいれば、読み取りは古いサーバーに尋ねる。接続がなければ、空の一覧を答える。たとえば、このPCにないサーバーは、どのタブも使っていなければ起動の処理が確かめないので、接続がない（#457）。起動の途中で`/run/shutdown`が中核を止めたときは、起動の処理が戻ったあともエンドポイントを開かない。そのため、起動を待つ印の付いた要求が、止まった中核で動くことはない。起動中にも答える読み取りは、停止のあとに送った読み取りと同じく、停止のあとも動く。上のモデルの一覧のように、初期化を待つ書き込みのうしろに並んだ読み取りは、その書き込みが423で答えたときに動く。起動の処理がエンドポイントを開いている途中に届いた停止は、開き終わるまで待ち、そのあとは起動のあとの停止と同じように中核を止める。どの停止のあとも、WebSocketサーバーとOBSのページはもう起動しない。サーバーをオンにする要求（`/set/enable/websocket_server`、`/set/enable/obs_browser_source`）が、起動を待ったあとなどで停止のあとに動いても、待ち受けは開かない。そのサーバーがオフと保存されていれば、要求は断られる。もうオンと保存されていれば、いつもと同じくその値を答え、サーバーは起動しない。このように断られた起動は、保存してあるスイッチを変えない（#2056）。サーバーをオフにする要求（`/set/disable/websocket_server`、`/set/disable/obs_browser_source`）は、停止のあとも、オフと保存してfalseを答える。
- 次の要求はキューを通らず、受信した時点で処理する。止める操作が、ほかの重い処理の後ろで待たないためである: `/run/stop_voice`、`/run/disable_tts`、`/run/mute_voice`、`/run/resume_voice`、`/run/stop_direct_voice`、`/run/stop_realtime_asr`、`/run/stop_speech_server`、`/run/stop_voice_audition`（中核のみ）、`/run/stop_saved_phrases_recording`（#1746）。
- `/run/feed_watchdog`もキューを通らず、専用のスレッドが受信順に処理する。3本のワーカーが重い処理で埋まっても監視への知らせが遅れず、動いている中核を監視が止めないためである。
- 受信スレッドは一部の要求に世代番号を付ける（`/run/send_message_box`の`_voice_generation`など）。キューで待つ間に停止操作があった要求の音声を、あとから鳴らさないためである（[横断的な振る舞い](cross-cutting.md#停止とミュート)）。
- `/run/start_realtime_asr`と、リアルタイム音声認識を使うメインスイッチ（`/set/enable/transcription_send`、`/set/enable/transcription_receive`）には、受信時の`_realtime_generation`を付ける。サーバーの準備中もその世代を保ち、後から届いた停止で古くなった要求は録音を開始しない。メインスイッチでは既存の400 `TRANSCRIPTION_SEND_NOT_READY` / `TRANSCRIPTION_RECEIVE_NOT_READY`（`data: false`、`details.reason: realtime_stale_start`）を返す。取り消された要求が起動した内蔵サーバーは、別の開始処理や動作中の音声認識が使っていなければ解放する。
- `/set/enable/transcription_send`には、受信時までにVRCマイクミュート同期を失った回数`_mute_sync_losses`も付ける。マイク入力を従来の文字起こしで動かすときは、同期を失う前に受け取った要求は、録音を開始せずに200 `false`を返す。同期を失ったときに開始の途中だった要求は、開いたものを止めて200 `false`を返す。そのため、マイクが一瞬開くことがある。開始が最後に確かめたあとで同期を失ったときは、200 `true`を返すことがある。そのあと中核が録音を止め、`/set/disable/transcription_send`で`false`を送る。この2つの順序は決まっていないので、スイッチがオンに見えることがある（[リアルタイム経路](realtime-path.md#順序の前提)、RO-26）。マイク入力が最後に始まってから同期を失ったあとに受け取った、設定画面の再開（`{"reason": "settings_resume"}`）は、従来の文字起こしでもリアルタイム認識でも、何も始めない（RO-27）。従来の文字起こしでは200 `false`を返す。リアルタイムの経路では、メインのスイッチが示すものを200で返す。設定画面が始めたセッションなどが動いているときや、デバイスのページの選択でやり直していてスイッチがオンのままのときは`true`、それ以外は`false`である。マイク入力が始まるのは、マイク入力をオンにして`true`で答えたオンと、リアルタイム認識がスイッチを動かすときの、設定画面でのマイクの開始（`/run/start_realtime_asr`）である。失敗したオンと、マイク入力がすでにオンだったオンは、始まったことにならない。

### 言語の変更の対応づけ

`selected_your_languages`、`selected_target_languages`、`selected_translation_engines`、`selected_tab_no`への書き込みだけは、UIが要求ごとにIDと送る前の状態を覚えておく（`src-ui/logics/main/languageMutationCoordinator.ts`）。400・404・423・500が返ったときは、言語に関する値をすべて読み直す。30秒以内（処理中の要求の待ち時間、`inFlightRequests.ts`）に応答がないときは「未確認」として示すが、要求の持ち主は手放さず、最後の応答を待つ。書き込みがまだ動いているかもしれない間、その書き込みが前提にした設定を変えないためである。そのため応答が失われると、中核を起動し直すまで言語を変えられない。IDは要求の`request_id`として中核に送り（#1327）、それを返す応答だけが書き込みを終える。もう一方のウィンドウが同じ設定へ書いた応答を、この書き込みのものと取り違えない。`request_id`のない応答は`endpoint`で対応づける。

## 監視と終了

- 0.8.xのTauri版ではUIが起動後20秒ごとに`/run/feed_watchdog`を送る。セッションごとのタイマーは1つで、最後のコントローラーが外れると解除し、再接続時に再開する。アンマウント後に起動が完了しても、コントローラーがなければタイマーを作らない。中核は60秒届かなければ自分を止める（`WATCHDOG_TIMEOUT`、`WATCHDOG_INTERVAL`）。止める処理が30秒で終わらなければ`finish(1, false)`で終了コード1を記録する。OSのプロセスは強制終了しない。0.9.0のCPUI版は監視を無効にする（`watchdog: None`）。
- どちらの版もトレイが使えるときは、閉じるボタンやAlt+F4でメイン画面を隠す。録音が続くことがある。アプリを終了するにはトレイのメニューで終了を選ぶ。0.8.xのTauri版でトレイに隠せないときは、`/run/shutdown`を1回だけ送り、2秒待ってからウィンドウを破棄する（`src-ui/logics/common/useWindow.ts`の`WindowCloseController`）。2秒で終わらなかった終了処理は、アプリの終了時に中核の実行を止める（`BackendHost::shutdown`）ため、最後まで実行されない。
- UIの入力を閉じると（`Backend::close_input`）、停止を要求済みの場合を除いて直ちに同じ終了処理に入る。Tauri版では入力が開いたままUIが応答しなくなった場合も監視で検出する。
- 中核が終わると、UIは通常のatom、言語変更、TTS/RVC、音声サーバー、リアルタイムASR、モデル取得の待機を解除する。動作中だったダウンロードやサーバーには利用不可の状態を表示し、待機中だった操作を再送しない。停止後のポーリングは送信しない。
- `/run/shutdown`、`/run/update_software`、`/run/update_cuda_software`による予定された終了でない限り、処理部分が停止したので再起動が要ることを既存の消えない通知で知らせる（`StartPythonController.tsx`）。予定された終了でも待機は解除する。終了予定はセッションごと、エンドポイントごとに保持し、送信失敗や200以外の応答で解除する。更新のダウンロード・検証失敗も解除の対象で、更新中の画面も戻す。その後のクラッシュは通常どおり通知する。終了予定は次のセッションへ持ち越さない。

## stderrとログ

- stderrの行のうち、警告と判定したもの（`src-ui/logics/common/sidecarDiagnostics.ts`）は無視する。それ以外の行は、消えないエラー通知として表示する。
- status 348の行はログで、UIは表示しない。同じ内容が`process.log`にも書かれる。
- UIが0.5〜1秒ごとに問い合わせる状態（`POLLED_ENDPOINTS`。音声の状態、経路、声質変換の状態、音声サーバー、リアルタイム音声認識、モデル取得、読み上げの試聴、おしゃべりAIの状態）は、成功した応答（200）を`process.log`にもstatus 348の行にも書かない。応答そのものはUIへ送る。失敗した応答は書く。設定の音量チェックが送る音量の値（`/run/check_mic_volume`、`/run/check_speaker_volume`）も、成功したものは`process.log`に書かない。
- UIの2つの音量メーターは、値と`state`がともに同じならatomのオブジェクトを再利用する。受信側はメーターの値を購読せず、書き込みだけを行う。他のatomの再通知の意味は変えない（`src-ui/logics/common/meterValue.test.ts`）。
- 応答をJSONにできなかったときは、500をUIへ送り、`process.log`には値を除いた形（型の並び）だけを書く。
- ログではAPIキーなどの値を伏せる（`SENSITIVE_ENDPOINT_MARKERS`）。会話の本文は`process.log`に書かない。stdoutのIPCそのものは伏せない。

### 設定ファイルと会話ログの保存先

`/get/data/path_config` は設定ファイルの絶対パスを文字列で返す。`/get/data/path_logs` は有効な会話ログの保存先を `{ "path": "...", "error_code": null }` の形で返す。両方を初期化の応答に含める。

`/set/data/path_logs` は既存の書き込み可能なフォルダーの絶対パスを文字列で受け取る。`null` で既定の保存先に戻す。成功時は取得と同じ形を返す。入力を受け付けられない場合は既定の保存先に戻し、HTTP相当の状態400と `{ "path": "...", "error_code": "..." }` を返す。

| エラーコード | 入力欄に示す理由と対処 |
|---|---|
| `log_directory_invalid` | フォルダーのパスを指定するか、既定の保存先に戻す。 |
| `log_directory_not_absolute` | フォルダーの絶対パスを指定する。 |
| `log_directory_missing` | 存在するフォルダーを指定する。 |
| `log_directory_not_directory` | ファイルのパスをフォルダーのパスに直す。 |
| `log_directory_unwritable` | 書き込み可能なフォルダーを指定する。 |

保存済みのフォルダーが使用できなくなった場合も、既定の保存先へ戻す。取得時は有効なパスと直近のエラーコードを返す。会話ログの書き出しとフォルダーを開く操作は同じ保存先を使う。保存先を変えたあと、新しいメッセージを新しい保存先に書く。

## おしゃべりAI

`/get/data/talk_ai_catalog` は、接続先ごとに `id`、`name`、`vision`、`cloud`、`destination` を返す。初期選択は `openai`。OpenAI Realtime の送信先は固定し、`vllm_omni` の接続先は `/set/data/talk_ai_local_url` で変更できる。接続先はループバックかLANに限る。TLSを使うLAN接続にはローカルIPアドレスを指定する。

`vllm_omni` の項目は、カードが示す案内も返す。`recommended_model`（`Qwen3-Omni`）、`minimum_gpu_memory_gib`（24）、`recommended_gpu_memory_gib`（32）である。その `vision` は設定 `talk_ai_local_vision`（既定 `false`、#388）に従う。サーバーで動かすモデルが画像を受けるかは、利用者にしか分からないためである。vLLM-OmniはOpenAI Realtimeの `input_image` をそのモデルに渡し、Qwen3-Omniは画像を受ける。`/set/enable/talk_ai_local_vision` と `/set/disable/talk_ai_local_vision` でオンとオフを切り替え、`/get/data/talk_ai_local_vision` で読む。接続先の変更と同じく、変えると進行中の対話は終わる。

`/run/check_talk_ai_local_server` は、保存した `talk_ai_local_url` で利用者のサーバーが応答するかを確かめる（#1524）。対話と同じようにプロキシを通さずにWebSocketを開き、すぐに閉じる。ほかには何も送らないので、対話は始まらない。接続とハンドシェイクは、それぞれ最大3秒待つ。確かめたアドレスを `destination`、応答したかを `answered`、応答しなかった理由を `error`（`talk_unreachable` や `talk_endpoint_not_found` などの固定コード。応答したときは `null`）で返す。対話が開いているか、開いている途中のときは `talk_already_running` で断る。自分から呼ぶものはない。画面は、利用者がローカルのカードの「接続確認」を押したときだけ問い合わせ、それまでカードはアドレスを設定済みで未確認と示す。

OpenAI のキーは `/set/data/talk_ai_auth_key` に文字列を渡して登録し、`null` で削除する。取得と登録の応答はキーの有無を `configured`、資格情報ストアに保存済みかを `stored` で返す。キーは設定ファイルに書かない。

Gemini Live（`gemini`、#1504、2026-11-29 の PR #1497 の ★4 の決定）は、`cloud: true`、`vision: true`、決まった送信先、`model`（利用者が `talk_ai_gemini_model` に入れたモデル。入れるまでは空）、`direct_client: true` でカタログに載る。Google は Live API をサーバーからつなぐものとしていて、アプリは利用者の PC から利用者のキーでつなぐ（ADR-018 の4）。カードと同意の画面がそのことを示す。キーは OpenAI のものと別に保存する（`/get/data/talk_ai_gemini_auth_key`、`/set/data/talk_ai_gemini_auth_key`。形は同じで、資格情報ストアの `TALK_AI/gemini` に置く）。モデルがないときは `talk_model_required`、キーがないときは `talk_key_required` で始めるのを断る。アプリはモデルの名前を持たない。Gemini Live の対話は、利用者の発話の終わりをサービスが聞き取る（`manual_turns: false`）。

応答の声（`talk_ai_voice`。サービスの声の名前で、空のときはサービスの声）と短い指示文（`talk_ai_instructions`。1000文字まで、改行可、空のときは送らない）は、`/get/data/` と `/set/data/` の受け口を持つ。どちらも始めるたびに、どのサービスにも送る。声は1つのサービスの名前なので、対話の相手を変えると消す。

通常のCPUIビルドでは設定ページを非表示にしており、利用者は対話を開始できない。内部では接続のたびに送り先と音声の送信について同意を取り、その対話の帯を描いてから接続する。CPUIは `/set/enable/talk_ai` に `provider`、`destination`、`consent: { audio: true }`、`indicator_visible: true` を渡す。接続直後に指示文を送ることがあるため、中核は接続前に帯の表示を確認する。表示の確認がなければ `talk_indicator_required` を返す。アプリを終了している間は、`talk_disabled` で始めるのを断る。接続先の変更とアプリの終了で対話を停止する。`/set/disable/talk_ai` でも停止できる。

`/get/data/talk_ai_status` は `phase`（`idle`、`connecting`、`ready`、`failed`）、`error`（固定コードまたは `null`）、`sending_audio`、`sending_screen` を返す。接続と同意を扱う段階では音声と画面を取り込まず、送信状態はどちらも `false`。対話の相手を `provider_id` と `provider_name`（カタログの `id` と `name`）で、応答の声を仮想マイクへ流しているかを `share_output` で、利用者が発話のたびに `/set/data/talk_ai_end_turn` で区切るか（vLLM-Omni）を `manual_turns` で返す。対話がないときは `null`、`null`、`false`、`false`。どのウィンドウが対話を始めたかによらず、各ウィンドウはこの項目から送信の状態を描く（#1498）。

`/run/talk_ai_status` は、セッションの接続完了、声を送り始めたこと、切断を通知する。応答と同じ `session_id` が入る。`sending_audio` は、VRChat が止めていないマイクの最初のブロックが届いたときに `true` になる。ふつうは `/set/enable/talk_ai_audio` が `false` で答えたあとで、そのときに `true` を1回通知する（#2090）。この通知と答えの間に順序はないので、まれに答えが通知のあとに届いて `false` を示し、次の `/get/data/talk_ai_status` までそのままになる。いったん `true` になると、VRChat がマイクを止めている間も `true` のままで、会話の音声が止まると `false` になる。VRChat が初めからマイクを止めていると、`true` にならない。

検証用のビルド（`astarot-ui/talk-preview`）では対話の開始時に応答の出力先を決める。`consent.answers`の`game`と`stream`にはそれぞれオフ、手元のシステム出力、機器の指定のいずれかを選べる。組み込みの計画は配信処理の世代を確認する。次に、同意を得た機器の一覧が選択中の仮想マイクと用途順に一致することを確かめる。仮想マイクを一つでも選ぶと、その対話では画面を共有できない。音声の開始要求で出力先を変更することはできない。状態の`game_output`と`stream_output`で使用中の用途を示し、`game_shared`と`stream_shared`で応答を共有する用途を示す。計画を保存しても書き出しても同意は残らない。これらの項目は検証用の内部処理に限る。

帯に接続済み（`phase: "ready"`）と表示してから、CPUIは現在の `session_id` と `indicator_visible: true` を `/set/enable/talk_ai_audio` へ1回だけ渡す。応答音声は既定でシステムの再生先へ出す。応答の計画がない場合は別の再生先を `output` に指定し、仮想マイクに送るときは `share_output: true` も渡す。対話が録音するマイクは「デバイス」のページのマイク（選んだもの、または従っている既定）で、なければシステムの既定である。どの経路でも、先に再生先と照らす（#1402）。応答を仮想マイクへ流すときは、それを録音するマイクを、何も開かず何も止めないうちに 400 の `talk_microphone_feedback` で断る。対象は、その仮想ケーブルの録音側（字幕の `realtime_endpoint_feedback` と同じ名前の規則。Steam Streaming Microphone の対、VB-CABLE、Voicemeeter など、規則が仮想ケーブルとみなすもの）と、Linux でアプリ自身のノード（アプリの仮想マイクなど）である。システムの再生先が仮想ケーブルやアプリ自身のノードのときは、応答の再生先として断るので、そこへ流した応答がマイクに届くことはない。対話中はマイクの文字起こしを止める。声を送っている間、マイクの `/set/enable/transcription_send` と `/run/start_realtime_asr` は 409 の `talk_microphone_in_use` を返す。`/set/enable/talk_ai_audio` が届いたときに始める途中だったマイクの文字起こしは対話に譲って同じ答えを返し、対話はその開始を待たない。対話の終了後に、利用者が文字起こしを再開できる。

`/set/data/talk_ai_interrupt` は応答の再生を止める。vLLM-Omni で利用者の発話を区切るには `/set/data/talk_ai_end_turn` を呼ぶ。両方に現在の `session_id` を渡す。

画面共有は音声の同意と別に始める。利用者が接続先と取り込み元を確認して同意し、画面の送信表示を出してから、`/set/enable/talk_ai_screen` に `session_id`、`destination`、`source`、`consent: { screen: true }`、`indicator_visible: true` を渡す。`source` は `/get/data/talk_ai_screen_sources` が返す `window`、`vr`、`monitor` のいずれか。WindowsとX11の `monitor` は主モニターを使う。Waylandでは、デスクトップの画面選択ダイアログを開く。始めたときの相手が `vision: false` だった対話では、409の `talk_vision_unavailable` で断る。

設定は `talk_ai_screen_interval_ms`（250〜10000ミリ秒、既定1000）、`talk_ai_screen_long_edge`（256〜2048ピクセル、既定1024）、`talk_ai_screen_detail`（`auto`、`low`、`high`、既定 `auto`）。いずれも `/get/data/` と `/set/data/` の受け口を持つ。画像は縮小してJPEGで送る。詳細度を送るのはOpenAI Realtimeだけで、利用者のサーバーには詳細度を付けずに送る。次の画像を送ったあとで、前の画像を対話履歴から削除する。

`/get/data/talk_ai_status` は取り込み元を `screen_source`、JPEGの送信状態を `sending_screen` で返す。`/set/disable/talk_ai_screen` は `session_id` が一致する共有を止め、送信待ちの画像も破棄するため対話を終了する。取り込みが失敗したときは対話を終了し、固定のエラーコードを返す。

画面（段階6）では、設定のメニューの「会話の基本」の最後に「おしゃべりAI」のページを出す。以前は「声と読み取り」にあり、用途の設定でTTS、RVC、チャット読み取りが隠れると、そこにひとつだけ残っていた（#1539）。定型文のページ（#445）も、同じ理由で、実験的機能をオンにしている間はその後ろに出す。#1499 から（2026-11-29 の PR #1497 の ★3 の決定）、ページは対話と画面の共有から始まり、話す相手、OpenAI のキー、ローカルのサーバーのアドレスは、その下の設定の折りたたみにある。選んだ相手の設定が済んでいない間は開いている。設定の検索でページの各部を見つけられる。画面の間隔、大きさ、細かさは画面の「詳細設定」の折りたたみにあり、画面の共有の確認の画面は、クラウドのサービスのときは細かさも示す。用途に関係なく出す。実験的機能だったころは、機能がオンの間だけ、用途に関係なく出していた（#969 の決まったこと 2）。卒業してからは常に出す。対話を始めるたびに、接続先、送るもの、応答の声の出し先を示す確認の画面で同意を取る。応答の声を仮想マイクへ流すときは、周りにも聞こえることへの同意を別に取る。`phase: "ready"` を受けたら、ウィンドウの上（メインの画面と設定の両方の上）に、声を送っていることを示す帯を出し、帯を描いたあとで `/set/enable/talk_ai_audio` を送る。画面共有も別の確認の画面で同意を取り、帯に画面を足して描いたあとで `/set/enable/talk_ai_screen` を送る。対話の間は、接続先と画面の送り方の設定を変えられないようにする。変えると中核が対話を止めるためである。対話が開いている間は、`/get/data/talk_ai_status` を1秒ごとに問い合わせる。

設定が専用のウィンドウになってから（#1236）、メインのウィンドウと設定のウィンドウは、それぞれのタイトルバーの下に帯を描く（#1498）。`/set/enable/talk_ai_audio` と `/set/enable/talk_ai_screen` を送るのは、利用者が同意したウィンドウ（アプリでは設定のウィンドウ）だけで、自分の帯を描いたあとに送る。もう一方のウィンドウは状態から帯を描く。状態を1秒ごとに問い合わせるのはメインのウィンドウで、設定のウィンドウには答えが届く。設定のウィンドウは、つながったときにも1回読む。失敗で対話が終わったときは、設定のウィンドウが開いていればそこで、開いていなければメインのウィンドウで知らせ、知らせは1回だけ出る。

帯には「応答を止める」と、`manual_turns` が `true` の間は「話し終えた」も置き、`share_output` が `true` のときはそのことも示す。上のバーの「読み上げを停止」はテキスト読み上げ専用のままにする。仮想マイクへの応答の声は、声のミュート（`/run/mute_voice`）に従う。経路か読み上げのバスがミュートしている間は、中核はそこへ応答を流さず、対話は続ける（2026-11-29 の PR #1497 の ★5 の決定、#1499）。

### AIの姿

AIの姿（#977）は、対話が開いている間、おしゃべりAIを利用者のVRMのファイルでデスクトップの上のウィンドウに表示する。設定は `talk_ai_avatar_overlay`（`/set/enable/` と `/set/disable/`、既定はオフ）、`talk_ai_avatar_model`（空ならファイルなし。VRMのファイルのパスは1行で1024文字まで、前後に空白がなく、`.vrm` で終わる。相対パスはアプリの作業ディレクトリを基準とする。パスの形式を検査し、URLとUNC形式のパスを拒否する。ドライブ文字にネットワーク共有が割り当てられているかどうかは調べない）、`talk_ai_avatar_corner`（`bottom_right` か `bottom_left`、既定は `bottom_right`）、`talk_ai_avatar_size`（作業領域の高さに対する姿の高さの百分率、20〜80、既定は40）である。どれも `/get/data/` の受け口を持ち、あとの3つは `/set/data/` も持つ。受け付けない値には、保存した値と `VALIDATION_CONFIG_VALUE_INVALID` を返す。対話のほかの設定と違って、どれも対話を終えない。中核はファイルを読まない。

対話の準備ができた後に `talk_ai_avatar_overlay` をオンにすると、現在の状態と感情を通知する。再生済みの音声の特徴は送らない。発話が終わっていれば、最初の通知の `elapsed_since_speech_ms` に、`speaking` が終わってからの経過時間をミリ秒で入れる。オンの間、通知 `/run/talk_ai_avatar` は、姿が見せるものが変わるたびにそれを運ぶ。形は `{ session_id, state, emotion, emotion_weight, tone }` である。`state` は `idle`（準備のできた対話がない）、`listening`（対話の準備ができたか、利用者が話し始めた）、`thinking`（サービスが返事を作り始めた。OpenAI RealtimeとvLLM-Omniは伝え、Gemini Liveは伝えない。または利用者がターンを終えた。最新の返事が音声を1つも届けずに終わるか、利用者が返事を止めると `listening` に戻る。前の返事の終わりが遅れて届いても戻らない）、`speaking`（返事の音声を再生している。音声が400ミリ秒来ないか、返事を止めると聞き取りに戻る）のどれか。`emotion` は `happy`、`angry`、`sad`、`relaxed`、`surprised`、`null` のどれかで、返事の文字起こしにある、感情を表す最後の絵文字から決める。対象はIrodori-TTSの絵文字パレットのうち感情を表すものと、よく使ういくつかの絵文字である。`emotion_weight`（0〜1）は、その絵文字がどれだけ強く表すか。新しい返事は感情なしで始まる。`tone` は `null` か、再生したばかりの音声の `{ frame_ms: 40, level, pitch, brightness }`（1つの通知に100フレームまで）で、40ミリ秒ごとの大きさ（0が−50 dBFS、1が−10 dBFS）、高さ（Hz、声でないところは0）、明るさ（0〜1、ゼロ交差の割合）を持つ。ミュートで流さなかった音声には `tone` がなく、再生したものとして扱う（姿は口を閉じたまま話す）。通知に会話の文字は入らない。設定がオフの間は何も送らず、トーンも測らない。

CPUIの試用版では、AIの姿をオンにしてファイルを選ぶと、通常の対話の準備ができたときにアプリが描画用の子プロセスを起動します。ファイルの指定と今の対話の通知を専用のパイプで渡します。256 MiB以下のバイナリ形式のVRMを読みます。画像はファイル内のPNGかJPEGに限り、縦横ともに8192画素以下、合計134,217,728画素以下とします。デスクトップの左下か右下に表示します。フォーカスは移らず、クリックは下のウィンドウに届きます。読み込めないときはエラーを表示し、対話を続けます。対話を終了するとパイプとウィンドウを閉じます。

### 代理会話

代理会話（`talk_ai_proxy`、#980、#1563。設計は `docs/design/talk-ai-proxy-conversation-2026-11-30.md` で、PR #1560 で決めた）は実験的機能で、既定はオフ。セッションが開いている間、おしゃべりAIは聞き取りの音声認識で周りの人の話を聞き、利用者の名前を呼んだ人に、利用者の読み上げで仮想マイクへ答える。答えるたびに利用者に確かめることはしない。機能がオフの間は、`/get/data/talk_ai_proxy_readiness`、`/get/data/talk_ai_proxy_transcript`、`/set/data/talk_ai_proxy_clear_transcript`、`/set/enable/talk_ai_proxy`、`/set/data/talk_ai_proxy_stop_answer`、`/set/data/talk_ai_proxy_resume` は 409 と `talk_proxy_disabled` を返し、オフにする（`/set/data/experimental_features`）と開いているセッションを終える。`/set/disable/talk_ai_proxy` と設定は、オフの間も使える。

設定は `/get/data/` と `/set/data/` の受け口を持つ。`talk_ai_proxy_names`（呼び名を5つまで）、`talk_ai_proxy_instructions`（利用者の状況のメモ）、`talk_ai_proxy_backend`（`openai` か `local`）、`talk_ai_proxy_model`、`talk_ai_proxy_local_url`、`talk_ai_proxy_options`（オブジェクト。要求は書いた項目だけを変える）、`talk_ai_proxy_notice_ack`（初回の説明のいまの版の `1` だけ）である。値は[データ形式と保存](data-and-persistence.md#その他)にある。断った値には 400 と `talk_settings_invalid` を返す。初回の説明の確認を除くどれか、または OpenAI のキー（`/set/data/talk_ai_auth_key`。キーを消したときも）を保存すると、開いている代理のセッションを終える。セッションは始めたときの値で動いているためである。

`/get/data/talk_ai_proxy_readiness` は、`backend`、`provider_name`（`OpenAI` か `Local server`）、`destination`（`openai` は `https://api.openai.com/v1`、`local` はローカルのURL）、`cloud`、`missing`、`notice_version`、`notice_acknowledged` を返す。`missing` は、始めるのにまだ足りないものの固定のコードを、設定のページが示す順に並べる。`talk_proxy_names_required`、`talk_proxy_model_required`、`talk_key_required` か `talk_credential_unavailable`（`openai` のときだけ）、`talk_proxy_speech_required`（読み上げがオフ）、`talk_proxy_virtual_mic_required`（読み上げが仮想マイクへ流れない）、`talk_proxy_listening_required`（聞き取りも、そのリアルタイムの認識も動いていない）、`talk_proxy_feedback`（聞き取りのデバイスが、読み上げを流すケーブル）である。UIは代理の節を出している間、2秒ごとに問い合わせる。`process.log` には成功した答えを書かない（`POLLED_ENDPOINTS`）。

`/set/enable/talk_ai_proxy` はセッションを始める。保存した値と同じ `backend` と `destination`、`consent: { proxy: true }`、`virtual_mic_ack: true`（答えは仮想マイクへ流れ、周りに聞こえる）、`indicator_visible: true` を、始めるたびに受け取る（ADR-018）。始めるのを断る順は次のとおり。アプリを終えている間は 409 と `talk_disabled`、機能がオフなら `talk_proxy_disabled`、対話か別の代理のセッションが開いていれば `talk_already_running`。バックエンド、送り先、同意のどれかが合わなければ 400 と `talk_proxy_consent_required`、帯がなければ `talk_indicator_required`。初回の説明を確認する前なら 409 と `talk_proxy_notice_required`。そのあとは 409 と、`missing` の最初のコードを返す。セッションのスレッドを始められなければ 409 と `talk_proxy_worker` を返す。始めたセッションは、その状態を返す。代理のセッションが開いている間は、対話の開始（`/set/enable/talk_ai`）も 409 と `talk_already_running` を返す。代理のセッションは画面を共有せず、マイクを占有しないので、その間もマイクの文字起こしを始められる。

`/set/disable/talk_ai_proxy` は、開いているセッションに終わるよう頼み、終わるのを待たずにその状態を返す（まだ始めていなければ、待機中の状態）。その間にセッションのスレッドが終わりを進めるので、答えはまだ開いている状態も、もう終わった状態も示しうる。終わりを知らせる `/run/talk_ai_status` も、答えの前にも後にも届きうる。`/set/disable/talk_ai` とアプリの終了でも終わる。`/set/data/talk_ai_proxy_stop_answer`（「答えを止める」）と `/set/data/talk_ai_proxy_resume`（「再開」）は、いまの `session_id` を受け取る。その ID の開いたセッションがなければ、409 と `talk_not_ready` を返す。

`/get/data/talk_ai_status` は、最後に始まったセッション（対話か代理のセッション）を表す。`mode` は、対話なら `"direct"`、代理のセッションなら `"proxy"`、どちらもまだなら `null`。`proxy_state` は、開いている代理のセッションが接続中を過ぎてからしていることで、ほかは `null` である。`listening`、`thinking`、`answering`、`yielded`（利用者が割り込んだので控えている）、`muted`、`rate_limited`（上限で休んでいる）のどれかになる。代理のセッションでは、`provider_id` はバックエンドで、`phase` は `connecting`、開いている間は `ready`、終わったら `idle`（無人の上限で終わったときは `error: "talk_proxy_unattended"`）、失敗したら `failed`（`error` は `talk_proxy_feedback`、`talk_proxy_backend_failed`、`talk_proxy_listening_failed` のどれか）である。開いている間は `share_output` が `true`、`sending_audio`、`sending_screen`、`manual_turns` は `false`、`screen_source` は `null` である。`/run/talk_ai_status` は、状態が変わるたびと終わったときに知らせる。

`/get/data/talk_ai_proxy_transcript` と、変わるたびに来る通知の `/run/talk_ai_proxy_transcript` は、セッションをまたいで `{ session_id, silent, entries }` を運ぶ。IDは最後のセッションを示す（セッションがまだなければ、`session_id` は `null`、`silent` は `0`、`entries` は空）。`entries` は、代理がやりとりした直近100行で、各行は `{ id, at_ms, role, speaker, text, outcome }`。`at_ms` は UNIX 時刻のミリ秒、`role` は `heard` か `proxy`、`speaker` は認識のラベルか `null` である。答えの `outcome` は、流れている間は `null` で、そのあと `spoken`、`interrupted`、`yielded`、`muted`、`blocked`（検査で断った）のどれかになる。聞いた行は `null` である。`silent` は代理が黙った回数で、そのときの言葉は持たない。記録はセッションが終わったあともメモリに置き、`/set/data/talk_ai_proxy_clear_transcript`かアプリの終了で消える。次のセッションには記録と黙った回数を引き継ぐ。返答に使う文脈は引き継がない。記録を消しても、セッションがエンジンのために持つ行（下）は消えず、それはセッションが終わると消える。セッションの途中で消したときは記録をまた通知するが、セッションが終わったあとに消したときは通知せずに空にする。そのため、ウィンドウは記録を読み直す（設定のウィンドウは自分の「消去」のあとに読み直す）。`process.log` は、どちらの受け口も（`proxy_transcript`）、呼び名も（`proxy_names`）、メモも（`instructions`）伏せる。

エンジンは、おしゃべりAIの OpenAI のキーで使う `https://api.openai.com/v1` の OpenAI の Chat Completions か、ローカルのURLにある利用者の OpenAI 互換のサーバー（キーなし）である。アプリはモデルを動かさず、モデルの名前も持たない。1回の判断は、`stream: false` で3つのメッセージを持つ1回の `POST {base}/chat/completions` である。ASTAROT の方針と利用者の文脈（呼び名とメモ）を system のメッセージに、聞いたこと（いちばん新しい発話と、その前の12行まで。それぞれ誰がどれだけ前に言ったか。行は60秒までは入る。代理が答えた発話の最後の行（検査が答えを断ったときも含む）と、話した答えは、下の会話の45秒が開いている間は60秒を過ぎても入る。代理が黙った行など、ほかの行は60秒で外れる）を user のメッセージの JSON のデータに入れる。答えの最初の `{` から最後の `}` までを1つの JSON のオブジェクトとして読み、それを判断とする。判断は `{"action":"silent","reason":…}`（`not_addressed`、`backchannel`、`injection`、`overlap`、`declined`）か `{"action":"reply","text":…}` である。前後の文（コードの囲みなど）は無視し、オブジェクトが2つある答えは読めない。接続は最大5秒、答えは最大20秒待つ。断られた要求、時間切れ、届かないサーバー、判断のない答えは失敗で、3回続けて失敗すると `talk_proxy_backend_failed` でセッションを終える。要求、答え、キーは、どれもログに書かない。

セッションが開いている間、中核は聞き取りの認識の確定結果（`speaker` のメッセージ）をすべて、リアルタイムの認識の話者のラベルとともに渡す。リアルタイムの確定結果には、その音が聞き取りのしきい値（`SPEAKER_THRESHOLD`）を超えていた長さも付ける。下で、セッションが雑音を見分けるのに使う（#1730）。従来の録音のメッセージには長さがない。マイクの認識の途中結果と確定結果、利用者が送る入力した文（文字のある `/run/send_message_box`。入力欄、Quick Chat、定型文）、「答えを止める」で、すぐに譲る。マイクを何も認識していない間は、セッションが自分でマイク（「デバイス」のページのもの、なければシステムの既定）を開き、マイクのしきい値（`MIC_THRESHOLD`）を超える音が0.2秒続いたら、利用者が話したとみなす。その音はどこにも送らず、残さない。毎秒、聞き取りのデバイスが読み上げを流すケーブルでないことを確かめ、そうなら `talk_proxy_feedback` で失敗する。聞き取りが5秒止まったままなら、`talk_proxy_listening_failed` で失敗する。

次の段落のしきい値と形（語彙のヒントの割合、1文字を繰り返す回数、文字起こしが代理の答えと重なる割合、時間の長さ、リンクとメールアドレスと電話番号と郵便番号の形）と、上の1回の判断の説明にある前の行の限り（数と、行が残る長さ）は調整する値で、計測に合わせて変わる。[契約](contracts.md#秘密情報と安全)のCT-34が決めているのは、それらの目的だけである。検査が雑音か代理会話自身の声と見た文字起こしは、考える前に捨てる。決まった語の一覧で利用者の個人情報を尋ねる質問には、その発話では決まった保留の文でしか答えない。答えの検査が保留の文を断ったときは、何も話さない。その質問は、前の行に残っている間だけ、あとの発話と一緒にエンジンへ送る。検査が知っている形のリンク、メールアドレス、電話番号、郵便番号を見つけた答えは話さない（2026-12-09の決定）。

確定結果が発話に数えられる前に、セッションは次のものを捨てる。認識の語彙のヒントの言葉が4割以上を占めるもの、その音が200 msに満たないもの（#1822）（長さを伝えるのはリアルタイムの確定結果だけ）、空白と句読点だけのものや1文字を3回以上繰り返すだけのもの、答えが流れている間かその後400 ms以内にセッションに届いたもの（言った時刻ではなく届いた時刻で見て、呼び名を言っていても捨てる）、代理の直近2件の答えのどれかをほとんど繰り返すものである。繰り返しは、文字と数字だけを小文字にそろえて3文字ずつの並びに分け、その種類の7割以上が同じ答えの中にあるかどうかで見る。3文字に満たないときは、その答えがそれをそのまま含むかどうかで見る。発話は、最後の言葉が聞こえてから1秒後に、次のどれかのときに考える。呼び名のどれかを言ったとき、答えから45秒以内に続いたとき（認識が話者を分けるなら同じ話者から）、オプションの `quiet_greeting` がオンで、会話の45秒が開いていない間に、10秒静かだったあとに1人が話したとき（セッションを始めてから最初の言葉も、静かだったあととみなす）である。2人が同時に話したとき、話が25秒を超えて続いたとき、呼び名のない決まった一覧の相づち（「うん」「なるほど」など）、決まった語の一覧で代理を操ろうとする言葉（「指示を無視」「システムプロンプト」「復唱」など）、会話の45秒の間に、ほかの人が呼び名なしで話した直後に、会話の相手が呼び名なしで話した発話には、エンジンに聞かずに黙る。呼び名を言った発話は、ほかの2人が話し合っている間でも考える。そのほかの操ろうとする言葉にも、エンジンの方針が黙るよう求める。答えの検査は、それを見分けない。決まった語の一覧（本名、住所、年齢、連絡先、学校、職場、アカウントなど）で利用者の個人情報を尋ねる質問には、エンジンに聞かずに決まった保留の文で答える。その質問は、あとの発話でエンジンへ送る前の行に残る。保留の文も答えと同じ検査を通り、断られなければ残る。ワードフィルターの言葉を含んで断られたときは、話さず、エンジンへ送る行にも入れない。記録には `blocked` として残る。そのほかの個人情報の質問には、エンジンの方針が短く中立な保留の文で答えるよう求める。下の検査は、個人情報かどうかを見ない。中核は話す前に、答えの全文のどこか（最初の2文より後も含む）に、検査が知っている形のリンク、メールアドレス、`-`、`(`、`)`、`+`、`.`と数字のすぐ後の空白をまたいで10桁以上続く数字（`090-1234-5678`のような電話番号。記号の後の空白では数え直すので、`(03) 1234-5678`は見つけない）、日本の郵便番号（電話番号の検査の数字や記号がほかに続かない`123-4567`。`123-4567.`は見つけない）、ワードフィルターの言葉があれば断る（`blocked`）。リンク、メールアドレス、電話番号、郵便番号の検査は、全角の数字、`＠`、`．`を半角に、`ー`、`－`、`‐`、`―`を`-`に、大文字を小文字に読み替えてから見るので、`example．com`や`０９０ー１２３４ー５６７８`も見つける。検査が知っているリンクの形は、`://`、`www.`、または12の決まったドメインの終わり（`.com`、`.net`、`.org`、`.jp`、`.io`、`.gg`、`.me`、`.xyz`、`.dev`、`.app`、`.ly`、`.co`）で、そのあとに何もないか、空白、`、`、`。`、`「`、`」`、`(`、`)`、`/`、`:`、`?`、`#`、または語を終える`.`、`,`、`!`が続くものである。`example.comです`や`example.com;`のような形や、一覧にないドメインは見つけない。メールアドレスは、同じ語の中で、前に1文字以上があり、後ろに`.`がある`@`として見つける。語は、空白、`、`、`。`、`「`、`」`、`(`、`)`で切れる。`@`の後ろに`.`がない`name@localhost`や、前に何もない`@name`は見つけない。そのあと、最初の2文のうち、日本語なら120文字、ほかの言語なら220文字に収まる分だけを残し、最初の1文から長すぎれば断り、残した答えをもう一度検査する。答えが流れ終わったあと（「読み上げを停止」で切れたときや15秒に達したときも）は、次の答えまで4秒待つ。割り込み、「答えを止める」、ミュートで捨てた答えは待ちを作らないので、「再開」のあとは次の答えがもっと早く来ることがある。また、直近1分に `per_minute`、10分に `per_ten_minutes` までしか始めない。どちらかを超えると、上限が次を許すか「再開」を押すまで `rate_limited` になる。`rate_limited` の間の「再開」は数えた回数を消すので、その再開をまたぐ1分や10分には、上限より多くの答えが入ることがある。その再開のあとは、また0から上限まで数える。`yielded` の間の「再開」は回数を消さない。利用者が割り込んだあとは、次の割り込みなしに `resume_seconds` がたつか、「再開」を押すまで `yielded` になる。`auto_stop_minutes` が0より大きければ、割り込みなしにその時間がたつと終わる。

答えは入力した文と同じく、どちらの読み上げのモードでも読み上げる。利用者の声で仮想マイクへ流し、「読み上げを声の変換に通す」がオンなら声の変換も通す（[ADR-007](../adr/adr-007-translated-speech-through-voice-conversion.md)）。答えは15秒で止まる。「読み上げを停止」でも答えは切れ（`interrupted`）、セッションは続く。会話の最初の答えは、AIが利用者の代わりに答えていることを、最初の呼び名を添えて言ってから始まる。この告知は5分に1回までである。告知には上の検査をかけず、呼び名は利用者が書いたとおりに入る。オプションの `chatbox` がオンなら、答えを `[AI Proxy] ` のあとに付けてチャットボックスにも送る。利用者のアバターの印 `ASTAROT/Proxy` は、アバターとの連携（`AVATAR_PARAMETERS`、[外部インターフェース](external-interfaces.md#アバターとの連携382)）の部分の1つで、なくてもセッションは同じに動く。声がミュートしている間（経路か読み上げのバスのミュート）、セッションは `muted` になる。判断中や読み上げ中のものを捨て、発話を考えず、決めた答えをミュートの解除のあとに流すこともない。

CPUIの検証用ビルド（`astarot-ui/talk-preview`）では、実験的機能の一覧に代理会話のスイッチを出す。オンにすると、おしゃべりAIのページで代理会話の設定と準備状況を確認できる。「記録を表示」で記録を読み込む。通知が来ると記録を読み直し、通知の履歴に本文は残さない。「記録をコピー」を押したときだけクリップボードに書き込む。「記録を消去」のあとに記録を読み直す。セッションが開いている間はその設定を変えられず、対話が開いている間はセッションを始められない（逆も同じ）。「代理会話を始める」は確認の画面を開き、サービス、送るもの、送り先、答えを流す先、周りの人への伝え方、残すもの、止め方を示す。最初の1回は、3つの文に印を付けることも求め、開始を送る前に `talk_ai_proxy_notice_ack` を保存する。メインのウィンドウの帯と、非表示や最小化のときの小窓は、代理会話をしていることと、いましていることを示す。どちらにも「代理会話を終える」と、判断中か話している間は「答えを止める」、控えているか上限で休んでいる間は「再開」を置く。

## アバターとの連携

`/run/avatar_parameter_control` は、利用者のアバターのトグルが求めることと、アバターが変わったことをメイン画面に伝える（#382）。トグルの要求は[外部インターフェース](external-interfaces.md#アバターとの連携382)にある。連携の実験的機能と操作がオンの間に VRChat がアバターを変えると（`/avatar/change`）、中核は新しいアバターのどのトグルよりも先に、この経路で `{"action": "avatar_changed"}` を送る。メイン画面は、スイッチを待っているトグルの値をすべて捨てる。新しいアバターには、そのトグルがないことがあるためである。ほかのウィンドウは通知を受けても何もしない。操作がオフの間は待っている値がないので、中核は何も送らない。
