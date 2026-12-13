# Privacy

The stable release is 0.9.0 (CPUI). The notes about WebView2, Talk AI and Wayland window sharing apply to 0.8.x only.

## Usage data

ASTAROT sends its developers two kinds of events, to fix problems and to learn which features run well on which PCs. Turn them off under Settings → "Advanced" → "Send usage data".

| Event | When | What it holds |
|---|---|---|
| The app started | Once a day | The time it was sent, the app version, the OS and its version, the display language, the PC's hardware |
| An error happened | Once a day for each kind of error | The same, and the fixed name of the kind of error (its error code) |

The PC's hardware means:

- the CPU's name and its number of logical cores
- the amount of memory, rounded to a common size such as 8, 16 or 32 GB
- for up to four GPUs: the name, whether it is integrated or discrete, the amount of video memory, and the driver version when it can be read

![The dialog that asks about usage data, as 0.8.x shows it](/screenshots/en/telemetry-notice.webp)

You can read what is sent in the app itself. The notice shown before anything is sent (above) and Settings → "Advanced" both have "See what gets sent", which lists what your PC sends field by field and also shows the data itself. Under "Advanced" you can also read what has been sent so far. The new interface has the same notice, choices and setting in its own look.

- The text and audio of conversations, the names of microphones and speakers, user names, the PC's name and file locations are never sent.
- The receiver does not keep the sender's IP address or anything that tells one PC from another. The receiver runs on Cloudflare, though, and Cloudflare receives the sender's IP address as the other end of the connection.
- The receiver records when each event arrived and the country the connection came from, which Cloudflare derives from the sender's address.
- No number that identifies a PC is sent, but an unusual combination of hardware can suggest that two events came from the same PC.
- Before anything is sent, a dialog explains what is sent. Nothing is sent until you choose "Send" or "Don't send". "Decide later" puts the dialog away, and it comes back the next time the app starts.
- Starting the app with the environment variable `ASTAROT_TELEMETRY` set to `off` sends nothing, whatever the setting says. The earlier name, `VRCT_TELEMETRY`, works too.

Upstream VRCT's usage reporting (Aptabase telemetry) is not used. Even when an old key file remains, nothing goes to upstream.

## What is sent outside

Turning off usage reporting does not make every feature offline. Services you choose receive what they need to work.

| Feature | Sent to | What is sent |
|---|---|---|
| Machine translation APIs (DeepL, Google Cloud, Papago) | The service you choose | The text to translate |
| LLM translation engines (OpenAI, Gemini, Groq, OpenRouter, PLaMo, OpenAI-compatible, LM Studio, Ollama) | The service or server you choose | The text to translate, plus up to five recent messages: what you said in chat or into the microphone, and what the speaker transcription heard from others. Each comes with the time it was said (hours and minutes). When the game audio's voices are told apart, the letters of the voices that spoke ("A", "B" and so on) come too, but not the names you gave them |
| Checking translation and speech recognition engines | Services whose API key you saved | The API key and a request for the model list. At start only to the engines you have selected; to other engines when you select them. No conversation |
| Cloud speech recognition (Groq Whisper, OpenAI Whisper, Deepgram, a custom Whisper server) | The service or server you choose | The audio of each utterance |
| [Talk AI](../features/talk-ai) (OpenAI Realtime, Gemini Live, or your vLLM-Omni server). 0.8.x only: the new interface cannot start it yet | The service or server you choose (each start asks for consent) | Your microphone's voice until you end the conversation, the instructions you set, and — only after you start screen sharing and agree separately — pictures of the shared window, headset view or monitor |
| [Talk AI proxy conversation](../features/talk-ai-proxy) (experimental). 0.8.x only | OpenAI or the OpenAI-compatible server you choose (each start asks for consent) | Your call names and situation note, and recent speech as text (the newest words from Listening and up to 12 earlier lines, including earlier proxy replies). Each line carries how many seconds ago it was said and, when speaker diarization is on, the speaker letter ("A", "B" and so on, without the names you gave them). No audio and nothing from your microphone is sent |
| Model downloads | Hugging Face | The download request |
| In-app VOICEVOX runtime and voice pack downloads | GitHub (`github.com`, `release-assets.githubusercontent.com`) | The download request, after you agree to the terms |
| Voice changer (RVC) runtime download | Hugging Face, NuGet (`api.nuget.org`, for ONNX Runtime) and PyPI (`files.pythonhosted.org`, for the libraries an NVIDIA GPU needs) | The download request |
| Download of the runtime for translating on the GPU (ONNX Runtime's CUDA or DirectML build) | NuGet (`api.nuget.org`), and PyPI (`files.pythonhosted.org`) for NVIDIA's libraries with the CUDA build | The download request |
| Download of llama.cpp's server for translation LLMs | GitHub (`github.com`, `release-assets.githubusercontent.com`) | The download request |
| Sending to the chatbox | VRChat (OSC; your PC by default, or the device set in "OSC IP address") | The text you send |
| VRChat integration (OSCQuery, can be turned off) | Your PC only (mDNS; nothing leaves your PC) | A notice that the app is running, named `ASTAROT:<start time>` with its ports. It holds no PC name or user name |
| Usage data (can be turned off) | The developers of ASTAROT (Cloudflare) | That the app started, the kind of an error, and the PC's hardware |
| Update check (at start, can be turned off) and update download | Both the Stable and the Beta channel ask GitHub through the developers of ASTAROT (Cloudflare). The download comes from GitHub | A request for the latest version and the download. No conversation, voice or settings. Not made by deb or rpm installs |

The translation engine you choose also translates what the speaker transcription hears from others and the chat bubbles that chat reading reads.

On Windows, 0.8.x draws its window with a component from Microsoft (WebView2), which connects to Microsoft's servers. This is WebView2's own traffic, not the app's: safety checks (SmartScreen) and checks for updates to its components. The app's settings cannot stop it. WebView2's crash reports (crash dumps) are not sent to Microsoft; they stay on your PC, where they pile up and can contain conversation text. The optional diagnostic data WebView2 collects follows Windows' Settings → "Privacy & security" → "Diagnostics & feedback" → "Diagnostic data". The new interface does not use WebView2, so it makes none of these connections.

If you download "ONNX Runtime · DirectML", its license says DirectML may collect information about you and your use of it and send it to Microsoft.

Local translation models, the bundled speech.cpp servers (speech, local speech recognition and realtime captions), in-app VOICEVOX (after its runtime and voices are downloaded), the voice changer (RVC) and chat reading run on your PC. The picture of a window you share for chat reading, and the `.vrm` file chosen for the Talk AI's avatar in 0.8.x, stay on your PC too.

You choose the speech recognition engine yourself the first time you turn transcription on. Audio is never sent to a service you did not choose, and the app does not switch to another engine on its own when a Local (speech.cpp) model is missing.

When you change the URL of an OpenAI-compatible endpoint or Custom Whisper, you enter the API key again. A saved key is never sent to the new URL on its own.

## What is stored on your PC

- The settings file (`config.json`), which holds the key for the OBS browser source and WebSocket and, with 0.8.x on Linux, what the desktop needs to share the same window again without its dialog. The new interface cannot share a window through that dialog yet.
- API keys for translation, speech recognition and, in 0.8.x, the [Talk AI](../features/talk-ai) (OpenAI Realtime and Gemini Live, kept apart from the other keys), which are kept in the operating system's credential store instead of the settings file: Credential Manager on Windows, the Secret Service (GNOME Keyring, KWallet and others) on Linux. Up to 0.5.2 the keys were kept in `secrets.json` in the same folder as the settings file (on Windows, encrypted so that only the signed-in user can read them back); the first start after updating moves them to the credential store. A key that could not be moved stays in `secrets.json` and keeps working. On Linux, if no keyring is running or it is locked, a key you enter lasts only until the app closes.
- Logs, recording what the app did. Remove personal data and conversation text before posting them in a report.
- Conversation logs, saved as text files only when "Auto save message logs" under Settings → "Advanced" is on.
- The audio of saved phrases: copies of the WAV files you chose and the voices you recorded, in the `saved_phrases` folder beside the settings file. "Remove" under Settings → "Saved phrases" takes the audio off a phrase and tries to delete its file. If the file cannot be deleted, ASTAROT tries again the next time the audio of any phrase changes, and the file can stay even then.

For the locations, see [Install](./install) and [Troubleshooting](./troubleshooting).

## Servers that run on your PC

The OBS browser source and WebSocket run only when you turn them on, and by default can be reached only from your PC (`127.0.0.1`). Connecting needs the key in the URL (see [OBS and WebSocket](../features/integrations)).
