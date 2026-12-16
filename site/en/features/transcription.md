---
route: transcription
---

# Speech recognition (ASR) and realtime captions

> **0.9.0** Open Settings → Speech recognition (ASR). On Windows, first choose “Local (speech.cpp)” as the recognition engine. Applying a model only selects the local engine if no engine is selected. If you already use a cloud engine, it stays selected.
>
> Select the bundled speech recognition server. Under “On your PC (speech.cpp)”, choose a recognition model and Silero VAD. For each missing model, review the license and size and agree to download it. Select the installed recognition model for the input you want to use.
>
> Open the ASTAROT control panel from the system tray. Turn on “Mic input” for your voice or “Listening” for the other person's speech. The detailed realtime caption controls below, transfer to a draft and speaker naming in the log are unavailable.

The steps and screenshots below are for 0.8.0 unless marked otherwise.

### Microphone captions in a separate process

If you run your own speech.cpp server with a recognition model and Silero VAD, select "External server" in Speech recognition settings. Enter its local URL, such as `http://127.0.0.1:8080`, and the model ID. These settings also apply to Listening.

Choose "Allow for captions only" to pass microphone audio through a separate ASTAROT process. Turn on Mic input to start. The captions stay out of chat, speech playback and Talk AI. If the process stops, check the server and turn Mic input on again.

Review access again after an app update or a change of server or model. Choose "Revoke and use direct recognition" to restore the usual message outputs the next time you start Mic input.



Turns your voice and other players' voices into text. The settings are under Settings → "Speech recognition (ASR)".

What you and others say appears as text in the conversation log on the main screen, and in the VR caption overlay too. "Multiple lines" shows what you and others say while it is still being recognized; "Single line" shows only the game audio, once a sentence is final (and translated, when translation is on).

## What you need

The speech recognition (ASR) server that comes with the app (speech.cpp) needs two models:

- a recognition model, which turns speech into text
- Silero VAD, which finds where someone is speaking

Neither comes with the app: download them, or point to files you have ([Model downloads](../guide/models), [Use your own models](../guide/custom-models#asr)).

| Model | Languages | Size | License |
|---|---|---|---|
| Qwen3-ASR 0.6B / 1.7B | 30 languages, detects the language | 0.78 / 2.03 GiB | Apache-2.0 |
| Parakeet TDT-CTC 0.6B ja dialogue | Japanese only (tuned for conversation) | 0.62 GiB | CC BY 4.0 |
| Parakeet TDT-CTC 0.6B ja | Japanese only | 0.62 GiB | CC BY 4.0 |
| ReazonSpeech v2 | Japanese only | 0.62 GiB | Apache-2.0 |
| Parakeet TDT 0.6B v3 | 25 European languages, detects the language (no Japanese) | 1.17 GiB | CC BY 4.0 |
| Haas-ja v1.0 | Japanese only | 0.61 GiB | Apache-2.0 |
| Cohere Transcribe 2.0 / 2.0 Nano (0.9.0) | 14 languages, detects the language | 2.14 / 0.46 GiB | Apache-2.0 |
| Nemotron 3.5 Transcribe 30B-A4B | 40 languages (a large model) | 17.69 GiB | OpenMDW-1.1 |
| Silero VAD v6.2 · F32 | (finds where speech starts and ends) | about 1.2 MB | MIT |

The sizes are those of the file speech.cpp fetches by default. Each recognition model also comes in other file types (quantizations), which you choose when you download it ([Downloading models](../guide/models)).

With the bundled server, microphone captions and game audio captions can use different models. Choose them under "Mic input's model" and "Listening's model" in "On your PC (speech.cpp)", from the recognition models on your PC; the catalog under "Models and servers" downloads them and says which input uses each. Listening starts as "Same as Mic input", one model for both. Another model runs on a second server, so the two use more memory. With the screen in Japanese, First-run setup picks a model that tells the language (Qwen3-ASR 1.7B when the GPU has room, otherwise Qwen3-ASR 0.6B) for Listening.

- If you talk with people who don't speak Japanese, choose Qwen3-ASR.
- "Detect automatically (auto)" needs a model that can detect the language, such as Qwen3-ASR.

## Steps

### First steps

1. Open "Models and servers" under "On your PC (speech.cpp)" in Settings → "Speech recognition (ASR)", and download a recognition model under "ASR + VAD". While no VAD model is set, Silero VAD is downloaded with it.

   ![The "ASR + VAD" section of "Models and servers" in Settings → Speech recognition (ASR)](/screenshots/en/asr-models.webp)

2. Under "Realtime captions" in "More settings" on the same page, choose which sound to turn into text. Your choice is saved at once.
   - "Mic input captions" transcribe the microphone chosen under "Microphone". At first it is "Same as the Device page": the microphone chosen under "Device", which the cloud engines record too. Another choice here overrides it for the captions only.
   - "Listening captions" transcribe other players' voices from "Listening output". Choose an output device that plays only VRChat's sound. If other apps play through the same output, their sound is transcribed too. At first it is "Same as the Device page" too, the speaker chosen under "Device".

   ![Settings → Speech recognition (ASR)](/screenshots/en/transcription.webp)

3. On the main screen, the "Mic input" switch starts and stops microphone captions, and the "Listening" switch does the same for game audio captions. If you chose the bundled server, turning a switch on always starts the server it needs. On Windows these switches run realtime captions while "Local (speech.cpp)" is the engine chosen under "Transcription engine used for speech recognition" ([Choose the speech recognition engine](#engines)). With "Check recognized lines before sending" on under "More settings" → "Mic input", recognized microphone lines go into the main window's message box instead of being sent right away.

After a restart, captions start off.

If a switch cannot turn on because the models are missing, or because the model does not recognize the chosen language, a dialog says so where the switch is and offers the fix: getting the recommended models (their size is shown before anything is downloaded), choosing the spoken language from the ones the model recognizes, or, for a model that cannot detect the language, getting Qwen3-ASR. A download starts only after you agree. The dialog can also open the setting itself.

[First-run setup](../guide/first-setup) can also choose and download the recognition model and Silero VAD.

#### Pauses and sensitivity

"Silence that ends an utterance" under "Realtime captions" sets how long a silence must last before an utterance is settled. The default is 0.4 s (0.5 s in versions up to 0.5). A shorter silence gives results sooner, but a pause in the middle of a sentence may split it into more than one message. To keep the earlier behavior, choose "0.5 s".

"Speech detection threshold" is how sure the server must be that a sound is a voice. Raise it in a noisy place and lower it for a quiet voice; by default the server decides. Changing either stops both captions, so save and start them again.

::: info Other players' words are not sent to VRChat
What ASTAROT transcribes from game audio is never sent to your chatbox or played into your microphone.
:::

### Tell speakers apart

Listening captions can show who is speaking. ASTAROT tells the voices apart and marks them "Speaker A", "Speaker B" and so on.

To use it, download and apply the diarization model under "Models and servers" → "ASR + VAD". This is the model that tells speakers apart (Nemotron 3 Diarization, about 106 MB, OpenMDW-1.1). It is used from the next time the server starts. To stop using it, clear "Diarization GGUF path (optional)".

- The conversation log shows "Speaker A". In the desktop caption overlay, a letter comes before the words and each person gets their own colour. In the VR caption overlay, "Multiple lines" shows it after "Receive" and "Single line" above the words.
- The OBS browser source shows the letter above the words, and WebSocket messages carry it too ([OBS and WebSocket](./integrations#who-spoke)).
- When the same person keeps talking, the conversation log shows who it is on the first line only, so their lines read as one run.
- Speakers are told apart by the sound of their voices, so their names are not known. People with similar voices can be taken for one person.
- When two people speak with little pause, their words end up in one caption. It then shows both, as "Speaker A, B".
- Each time you turn on "Listening", the letters are handed out again, so "Speaker A" may not be the same person as last time.
- Each caption takes about 0.3 seconds longer to be finalized (measured on an RTX 3060 Ti).
- A GPU is needed. A CPU alone cannot keep up, so while the server runs on the CPU, speakers are not told apart even with the model.
- Mic input captions do not tell speakers apart.

#### Name the speakers

Press "Speaker A" in the conversation log to give that voice a name. The name shows in the conversation log, the desktop caption overlay and the VR caption overlay (single line and multiple lines). A single-line caption already showing is not drawn again; the next one has the name. The OBS browser source and WebSocket show the name only when "Send the names given to voices" is on under Advanced (off by default).

Names last while this listening session runs and are not saved. When listening starts again, the letters are handed out again, so name the voices again too. The VR UI's conversation log cannot name voices.

### Add words to recognize

Use 0.8.0 to view, edit, import or export your dictionary. In 0.8.0 you can save up to 100 terms, counting both your own terms and built-in terms whose readings you changed.

Version 0.9.0 can apply up to 2,000 such entries from a saved dictionary but has no dictionary editor. If you return to 0.8.0 with more than 100 entries, it resets the dictionary and other real-time caption settings. Back them up first.

Under "Term dictionary", add words you want recognized and how to write them. Common VRChat terms are built in. From 0.6.0 you can edit their readings, remove individual terms and restore the defaults. Saved changes survive app updates.

Proper nouns such as world names and your friends' names are worth adding. The dictionary is used beyond speech recognition:

- Recognized text from any engine gets the written form you registered. A word written as one of its readings is changed too.
- Japanese speech reads a term with the reading you registered.
- AI translators (OpenAI, Gemini, Groq and the like) are told which of your terms a text holds, as names.

A reading that is also an everyday word changes that word too, so choose readings that no other word shares.

The term dictionary is under "Realtime captions" in "More settings". Enter the "Written form" and the readings, then press "Add term". To add many terms, use "Import from a file" to read a text file; importing replaces the current dictionary with the file's content. "Export to a file" keeps the dictionary in a file, to move it to another PC or keep a copy. Changes are saved at once. A term with a short reading, or a reading that is an everyday word, is more likely to be put in place of words it does not mean.

### Paste what you say into an input field

With "Voice typing mode" on under Settings → "Captions and VR", what you say is transcribed and pasted into an input field in VRChat or another app. The paste goes through the clipboard.

- While SteamVR is running, it brings the window of the app SteamVR is running (VRChat, for example) to the front and pastes there.
- When SteamVR is not running, the text is only copied to the clipboard.

On Linux it pastes into apps that run as X11/XWayland windows, such as VRChat under Proton. On KDE, the desktop asks once whether ASTAROT may control input devices when it first pastes. It cannot paste into a native Wayland window; the text is copied to the clipboard only.

### Choose the speech recognition engine (Windows) {#engines}

On Windows, the speech recognition used by the main screen's "Mic input" and "Listening" switches is chosen under Settings → "Speech recognition (ASR)" → "Transcription engine used for speech recognition". If you turn transcription on before choosing an engine, a "Choose speech recognition" screen opens.

The engines come in two systems. The choice lists them under the two names, and the page shows each system's settings below it in the same order.

- "On your PC (speech.cpp)": with "Local (speech.cpp)", audio is turned into text by a speech.cpp server on your PC, and it never leaves your PC. The switches run realtime captions. It needs a recognition model and Silero VAD ([What you need](#what-you-need)). Download them under this system's "Models and servers", or register model files of your own ([Use your own models](../guide/custom-models#asr)); a model you registered is marked "Your model".
- "API (cloud or your own server)": Groq Whisper, OpenAI Whisper, Deepgram and Custom Whisper server. Audio is sent to that service or server to be turned into text. An engine can be chosen once you open its line and register its API key. Custom Whisper server is a Whisper server you provide yourself, marked "Your server" ([Use your own models](../guide/custom-models#whisper-server)). At start the app contacts only the engine you have selected and servers running on your PC; any other engine has its key checked when you select it.

The app never switches from the engine you chose to another one on its own. Switching between "Local (speech.cpp)" and another engine turns "Mic input" and "Listening" off if they were on. Turn them on again to start with the new engine.

Local (speech.cpp) transcribes the languages its recognition model supports (30 languages with Qwen3-ASR, Japanese only with Haas-ja, ReazonSpeech, Parakeet ja and Parakeet ja dialogue). For other languages, use an API engine.

"Bundled server" and "External server" under "ASR server", first in "On your PC (speech.cpp)", are both speech.cpp servers. The external server is a speech.cpp server you start yourself on your PC. Either way, audio stays on your PC.

On Linux, "Mic input" and "Listening" always run realtime captions, whatever engine is chosen.

## Check that it works

Speak into the microphone or play game audio, depending on the input you enabled. Check that the recognized words appear in the conversation log.

## Troubleshooting

### If you used Whisper in an earlier version {#whisper}

The Whisper that ran inside the app went away in 0.3.0. Speech is now turned into text on your PC by "Local (speech.cpp)". The cloud Whisper engines (Groq Whisper, OpenAI Whisper, Custom Whisper server) work as before.

- If Whisper was your engine under "Transcription engine used for speech recognition" in 0.2 or earlier, 0.6.0 does not carry that choice over: no engine is selected. Choose one again in [First-run setup](../guide/first-setup) or Settings → "Speech recognition (ASR)". Versions 0.3 to 0.5 switched a Whisper choice to "Local (speech.cpp)" and showed a notice once.
- The Whisper model type and the processing device settings are gone. The recognition thresholds remain under "Whisper result filtering", used by Groq Whisper, OpenAI Whisper (whisper-1) and a custom Whisper server.

Whisper models downloaded by 0.2 or earlier are no longer used. From 0.6.0 the app neither counts nor removes them. To free the space, delete the `whisper` folder in `weights` inside the data folder ("Where settings and data are stored" in [Install](../guide/install)).

::: details What was checked
Telling speakers apart was checked on Windows 11 with conversations of two to six synthetic voices, not with human voices. The results are in the developers' [record](https://github.com/kein5/astarot/blob/main/docs/records/speaker-diarization-2026-11-13.md).
:::

See [Troubleshooting](../guide/troubleshooting) for fixes by symptom.
