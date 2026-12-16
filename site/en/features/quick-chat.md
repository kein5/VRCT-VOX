# Quick Chat and hotkeys

> **0.9.0** On Windows or X11, keep using your existing shortcut. On first launch, ASTAROT assigns Ctrl+Shift+Q if Quick Chat has no shortcut and no other ASTAROT action uses that combination. If another app uses it, the operating system may refuse registration. Choose another shortcut in Settings → Hotkeys. Wayland global shortcuts, the hexagram panel and Talk AI shortcuts are unavailable.

The steps and screenshots below are for 0.8.0 unless marked otherwise.

Quick Chat is a small window for sending text while you stay in your game, and hotkeys switch features with a key press. Both are set up under Settings → "Hotkeys". A phrase you use often can be saved and sent with one key, and it can play a sound of its own instead of being read aloud. Saved phrases are an experimental feature: turn on "Saved phrases" under Settings → "Experimental", then set them up under Settings → "Saved phrases".

![Settings → Hotkeys](/screenshots/en/hotkeys.webp)

## What you need

In 0.8.0, Quick Chat has no default shortcut. Go to Settings → "Hotkeys" and press "Open input window" or use a shortcut you assigned.

In 0.9.0, ASTAROT assigns Ctrl+Shift+Q once, even if you cleared the shortcut in an earlier version. If another action uses those keys, the Hotkeys page shows which one and leaves Quick Chat unassigned. If you clear the shortcut after the upgrade, it stays cleared.

## Steps

### Send text from a small window (Quick Chat)

You can send text from the Quick Chat window without bringing ASTAROT's main window forward. It works even while the main window is minimized. While Quick Chat is open, it stays in front of other windows.

- To check or change the shortcut, find "Open quick chat" under Settings → "Hotkeys" → "More settings". You can also press "Open input window" there.
- Enter sends the text, and Shift+Enter adds a line break. With "Message send button" under Settings → "Appearance" set to "Show and disable sending using the Enter key.", Enter adds a line break.
- Esc closes it. Your draft is kept.

Translation, sending to the chatbox and speech work the same as when you send from the main window.

#### Linux (Wayland) notes

Version 0.9.0 does not support global hotkeys on Wayland. Go to Settings → "Hotkeys", expand "More settings" and select "Open input window".

In development builds, choose a key under Settings → Hotkeys and leave the page. If the desktop asks, confirm the shortcut. Reopen Hotkeys to see which key the desktop assigned. If registration fails, select "Retry hotkey registration".

The following notes apply to 0.8.

On native Wayland, keys are registered through the desktop's shortcut service (GlobalShortcuts portal). The first time, the desktop asks you to confirm when you close the settings.

- On desktops without this service, open Quick Chat with the "Open input window" button.
- Bringing the small window in front of the game with a shortcut works on KDE (KWin) only.
- Under XWayland, while you use another Wayland app, hotkeys may not reach ASTAROT and Quick Chat may not come to the front.

### Send a saved phrase

You can save up to 8 phrases and send each with its own key. They suit phrases you use again and again, such as a greeting or "I have no mic, I talk in text".

Saved phrases are still being tested. Turn on "Saved phrases" under Settings → "Experimental" first; the "Saved phrases" page then appears in the menu. While it is off, the keys do nothing, but your phrases and keys are kept.

- Under Settings → "Saved phrases", write the phrase in the fields "Saved phrase 1" to "Saved phrase 8". It is saved when you leave the field or press Enter. All are empty at first.
- Assign a key in the field under it, such as "Key for saved phrase 1", and that key sends the phrase. No key is assigned at first.
- A phrase you send works the same as text sent from the input box. In 0.8.0 it appears in the conversation log. Your settings control whether ASTAROT translates the phrase, sends it to the chatbox or reads it aloud. It is read aloud only while "Text to speech (TTS)" is on. It is read in the changed voice while "Voice changer (RVC)" is on and "Speak through voice conversion" under Settings → "Text to speech (TTS)" → "More settings" is "On". A phrase with audio plays the audio instead (see the next section).
- A phrase is one line of up to 500 characters. VRChat's chatbox shows up to 144 characters.
- Pressing the key of a slot with neither a phrase nor audio sends nothing, and a notice says which slot is empty.
- In the tray's control panel (and with "Show the hexagram at the screen edge" on under Settings → "Appearance" → "Hexagram overlay"), the saved phrases with text or audio in them are also listed under the switches. Pressing one sends it.

### Add audio to a saved phrase

A saved phrase can have a WAV file, or a recording of the phrase read aloud by text to speech. The audio then plays instead of reading the phrase aloud. The words still go to translation and the chatbox. In 0.8.0 they also appear in the conversation log.

On Settings → "Saved phrases", the row "Audio for saved phrase 1" under the first phrase says what plays, and so on for each phrase. Without audio it says "No audio file. The phrase is read aloud." Choosing another file or recording again replaces the audio. "Remove" deletes it, and the phrase is read aloud again.

#### Choose a WAV file

1. In the phrase's audio row, press "Choose file" and choose a WAV file.
2. The row shows the file's name and how many seconds it plays.

- Only WAV files of up to 30 seconds can be used: mono or stereo, 8 to 192 kHz, with 8, 16, 24 or 32-bit samples. To use a sound in another format, such as MP3, save it as WAV in an audio editor first.
- ASTAROT keeps a copy of the file in the `saved_phrases` folder, in the same folder as the settings file (`config.json`). Moving or deleting the file you chose later does not change the phrase's audio.

#### Record the phrase

"Record" records the phrase as text to speech reads it now: in the voice and with the settings you use, in "Your language" on the main screen, and with the words as you wrote them. Nothing plays while it records, and nothing reaches VRChat.

1. Turn on "Text to speech (TTS)" on the main screen.
2. In the phrase's audio row, press "Record". It cannot be pressed until the phrase has words.
3. The row shows each step, such as "Recording: reading the phrase aloud…". When it ends, the row says that the recorded voice plays instead of reading the phrase aloud.

"Stop" ends the recording and keeps nothing. The audio the phrase had before stays. Turning off "Text to speech (TTS)" ends the recording the same way.

- When "Speak through voice conversion" under Settings → "Text to speech (TTS)" → "More settings" is "On", the recording keeps the voice converted with the voice model chosen under Settings → "Voice changer (RVC)". A voice whose terms do not allow a voice changer is kept as it is. In this case, turn off "Voice changer (RVC)" on the main screen while you record: the recording converts the voice on its own.
- The voice for the phrase's language has to be ready. Wait until "Text to speech (TTS)" has started before you record.
- One phrase is recorded at a time, and a recording can be up to 30 seconds long.
- If you change the phrase's words after recording, the row says so. The audio keeps the old words until you record again.

#### When the audio plays

- The audio plays only when reading aloud would: while "Text to speech (TTS)" is on, ASTAROT's audio output is not muted and "Chat voice" is not "Off / silent send". When "Chat voice" is "Translated text", the same audio plays in place of the translation.
- It plays as it is and never goes through the voice changer, even when "Speak through voice conversion" is "On". For a converted voice, record the phrase with that setting "On".
- "Stop speech" stops it, as it stops reading aloud.
- A phrase with audio and no words plays only the audio. Nothing appears in the conversation log or goes to the chatbox. If the audio cannot play, for example while text to speech is off or the output is muted, a notice says which phrase did not play and why.
- In the control panel of the hexagram overlay, a phrase with only audio shows the name of its file, or the words it was recorded from.

### Hotkeys

Under Settings → "Hotkeys" you can assign keys to the actions below. "Stop speech" and "Mute or unmute ASTAROT's audio output" are at the top of the page; the others are in "More settings".

| Action | What it does |
|---|---|
| Open quick chat | Opens the Quick Chat window |
| Toggle ASTAROT visibility | Minimizes the main window; the same key brings it back |
| Toggle Translation, Mic input, Listening | Flips the switch of the same name on the main screen |
| Stop speech | The same as "Stop speech" at the top of the main screen |
| Mute or unmute ASTAROT's audio output | The same as "Mute ASTAROT's audio output" at the top of the main screen |
| Toggle Text to speech (TTS), Voice changer (RVC) | Flips the switch of the same name on the main screen |
| End the Talk AI conversation | Ends an open Talk AI conversation (no hotkey starts one) |
| Stop the Talk AI answer | Stops the answer the Talk AI is speaking now |
| Done speaking (vLLM-Omni) | Ends your turn when talking with a vLLM-Omni server |
| Resume the proxy conversation | Resumes a paused Talk AI proxy conversation |

The keys that send saved phrases are not assigned on this page, but beside each phrase under Settings → "Saved phrases".

Hotkeys are paused while the "Hotkeys" or "Saved phrases" page of the settings is open, so they do not fire while you assign them.

On Wayland, a window minimized with the visibility hotkey comes back with the same key. Only KDE (KWin) can bring it in front of other windows.

## Check that it works

The checks below use the conversation log in 0.8.0. Version 0.9.0 has no conversation log. If you send text to VRChat, check its chatbox for your message instead.

Open Quick Chat and send a test message. Check that it appears in the conversation log. For a saved phrase, press its key and check that it appears in the conversation log. For a phrase with audio, turn on "Text to speech (TTS)", press its key and check that you hear the audio where you hear text to speech.

## Troubleshooting

If a key does not work, leave the "Hotkeys" and "Saved phrases" pages (or close the settings) and check its assignment. On Linux, see the Wayland notes above.

If a phrase's audio does not play, check that "Text to speech (TTS)" is on, that ASTAROT's audio output is not muted and that "Chat voice" is not "Off / silent send". If a recording or a file is refused, the message in the phrase's audio row says what to change.
