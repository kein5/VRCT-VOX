# State machine definitions

Each file here defines one state machine of ASTAROT: its states and the transitions between them, with what causes each transition. `tools/spec_diagrams.py` draws `docs/spec/reference/state-machines.md` from these files (decision 3 of [docs/design/reference-diagrams/README.md](../../docs/design/reference-diagrams/README.md)). A test next to the code checks each file against the real state machine, so a definition cannot drift from the code without a test failing.

| File | State machine | Code | Test that checks the file |
|---|---|---|---|
| `bundled-server.toml` | A bundled speech.cpp server, and its slot in the hub | `native/speech-server/src/server.rs`, `servers.rs` | `native/speech-server/tests/state_machine.rs` |
| `voice-route.toml` | The mute control of the managed voice route | `native/audio-routing/src/voice_route.rs` | `native/audio-routing/src/voice_route/tests/conformance.rs` |
| `talk-ai-conversation.toml` | A Talk AI conversation | `native/talk-ai/src/conversation.rs` | `native/talk-ai/tests/state_machine.rs` |

## Fields

The top of a file describes the machine.

| Field | Meaning |
|---|---|
| `title`, `title_ja` | Its name, in English and in Japanese |
| `summary`, `summary_ja` | What it controls, in one paragraph |
| `code` | The files that hold it, from the repository's root |
| `test` | The test that checks this file against the code |
| `generation`, `generation_ja` | Optional: how a generation number keeps a late call from acting on a newer state |

Each `[[state]]` is one state.

| Field | Meaning |
|---|---|
| `id` | The state's name, as the code names it: the variant of the enum that holds the state. Letters, digits and `_` |
| `description`, `description_ja` | What holds in this state |

Each `[[transition]]` is one transition, or the same transition from several states.

| Field | Meaning |
|---|---|
| `id` | The transition's name. The test has a driver of the same name, which takes the real machine through it |
| `from` | The state it leaves: a state's `id`, a list of them, or `"[*]"` for a machine being made |
| `to` | The state it enters: a state's `id`, or `"[*]"` for a machine that is done (nothing changes it any more) |
| `event`, `event_ja` | What causes it: a call, a message or something the system observes. The English text is the label in the diagram, so keep it short |
| `guard`, `guard_ja` | Optional: the condition under which the event causes it |
| `effect`, `effect_ja` | Optional: what the machine does as it changes |

A text is one line, without spaces at either end, and an optional text is given in both languages or not at all. Write the Japanese texts in the plain form (である・する), as the Japanese version of `docs/spec/` is written (`docs/writing/japanese-guideline.md`).

## Changing a state machine

When you change a state or a transition in the code, change its definition here in the same pull request, and its driver in the test. The test fails when the definition names a state the code does not have, misses one the code has, has a transition without a driver or a driver without a transition, or when a driver does not take the machine from `from` to `to`. Then regenerate the page with `python tools/spec_diagrams.py --write`.
