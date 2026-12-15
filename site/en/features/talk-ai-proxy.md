---
route: talk-ai-proxy
---

# Proxy conversation (experimental)

In builds with the experimental Talk AI switch, open Settings → Experimental and turn on Talk AI. If Experimental is missing, select More pages. This adds the Talk AI page and a separate switch for proxy conversation. Neither switch starts a conversation. Turning Talk AI off ends either kind of conversation.

- **Direct conversation.** ASTAROT sends your microphone audio and instructions to the service you choose. Sharing screen images requires separate consent.
- **Proxy conversation.** ASTAROT sends the service a transcript of recent speech around you, along with the names you answer to and your note. It sends no microphone audio or screen images.

Charges depend on your plan with the service.

## Start proxy conversation in builds with the Talk AI switch

1. Turn on "Talk AI proxy conversation" under Settings → Experimental. End any direct conversation.
2. Open Settings → Talk AI → Proxy conversation. Enter at least one name under "Call names". Choose a service and enter the model name. For OpenAI, enter your OpenAI API key on the Talk AI page. For a local server, check the server address.
3. Turn on speech recognition for game audio and text to speech. Send speech to a virtual microphone. Choose a different device for listening so the AI does not hear its own answers.
4. Return to "Proxy conversation" and select "Start proxy conversation". If you see the first-time notice, read and check all three items, select "Save these confirmations", then select "Start proxy conversation" again.
5. Check where the transcript goes and who can hear the answers. The AI answers automatically. If you agree, check the box to send answers to your virtual microphone and select "Agree and start". To stop, select "End proxy conversation".

## Earlier versions

Version 0.9.0 has neither feature. The rest of this page describes version 0.8.0.

While you are away from your desk or busy, the [Talk AI](./talk-ai) can answer people who call you by name in VRChat, on your behalf and in your own voice. It says that an AI answers for you, makes no promises for you, and stays quiet when it is not sure. It answers without asking you each time, so read this page before you turn it on. To talk directly with the AI by voice or show it your screen, see [Talk AI](./talk-ai).

Proxy conversation is still being tested. It may change or go away in a later version.

## What you need

- **Text to speech (TTS) into the virtual microphone.** The answers are spoken by your text to speech into the virtual microphone, so the people around you hear them as your voice. To send them through the voice changer (RVC) too, turn on "Speak through voice conversion" under Settings → "Text to speech (TTS)"; it is off at first. Set this up first: see [Text to speech (TTS)](./tts).
- **Listening to the people around you.** Turn on the speech recognition of the game audio, so that ASTAROT writes down what others say. See [Speech recognition (ASR) and realtime captions](./transcription).
- **A service that decides the answers.** Either OpenAI, with your OpenAI API key (billed to its account), or an OpenAI-compatible server you run on your PC or in your LAN, such as Ollama or LM Studio. ASTAROT does not include a model for this.

## Steps

### Turn it on

1. Turn on "Talk AI proxy conversation" under Settings → "Experimental". This only adds the "Proxy conversation" section to Settings → "Talk AI"; nothing listens or speaks yet.
2. In the "Proxy conversation" section, write your **call names**: the names people call you by in VRChat, separated by commas. Up to five, such as your display name, a nickname and how it is read.
3. Write **your situation**, a short note such as "Away for 10 minutes. Speak casually in Japanese." The proxy is told to say only what is written here, but the service can still get facts about you wrong.
4. Under "Who decides the answers", choose the service and enter the model's name as the service lists it, such as `gpt-4.1-mini` or `qwen3:8b`. For a local server, check its address (Ollama: `http://127.0.0.1:11434/v1`; LM Studio: `http://127.0.0.1:1234/v1`). The OpenAI key is the one under "Who you talk with" on the same page.

Until everything is ready, the section lists what is still missing under "Before it can start:". Text to speech and speech recognition are set on other pages, and their lines have a button to that page.

### Start and end it

1. Press "Start proxy conversation". A confirmation screen shows what is sent and where, how the answers play, how people are told and how to stop. The first time, it also asks you to check three points before you agree.
2. While it runs, a band at the top of the window says "Proxy conversation" and what it is doing: listening, deciding, answering, holding back, muted or paused by its limit. The control panel, opened from the tray icon, says the same, and while ASTAROT's windows are hidden, so does a small window at the top right of your screen.
3. To end it, press "End proxy conversation" on the band, on the Talk AI page, in the control panel or in the tray menu.

## How it behaves

### When it answers

- It answers only after someone says one of your call names, except a greeting in a quiet room when "Answer greetings in a quiet room" is on (see [Limits](#limits)). For 45 seconds after an answer, the same person can go on without the name; when the speech recognition does not tell people apart, anyone can.
- It waits for a short pause before it answers. It stays quiet when two people speak at once or when talk runs on for a long time. It is also told to stay quiet on side talk, other people talking to each other, videos and music, laughter and fillers, and attempts to make it say or reveal something, and it can still get these wrong.
- It is told not to promise or arrange anything for you, not to discuss money or trades, and not to answer questions about your personal information, such as your real name, address, age, contacts, accounts, school or work. To common questions about your personal information, it gives a fixed answer: it cannot answer that for you, so please ask you directly.
- Each answer is at most two short sentences. ASTAROT checks each answer and does not speak one with a link, an email address or a phone number in a form it recognizes.

### How the people around you are told

- The first answer of a conversation starts by saying that an AI answers for you, such as "This is Mio's AI stand-in.", at most every 5 minutes.
- If you link ASTAROT with your avatar's parameters (Settings → "Experimental" → "Link with your avatar's parameters", off at first) and keep its part "Show the proxy conversation on your avatar" on (the default), ASTAROT turns on the avatar parameter `ASTAROT/Proxy` while the proxy conversation is on, from when it is ready until it ends, also while it holds back, is muted or is paused by its limit. An avatar made to show it tells the people around you; other avatars do not change. See [Avatar parameters](./avatar-parameters).
- With "Also send answers to the chatbox" on, each answer also goes to the chatbox after `[AI Proxy]`.

### Taking over

- When you speak into your microphone, send text (from the input box, Quick Chat or a saved phrase) or press "Stop the answer", the proxy stops at once and holds back.
- It listens again after 20 seconds of quiet from you. "Resume" makes it listen again at once.
- "Stop speech" in the top bar cuts the current answer and keeps the proxy conversation. Mute silences it: nothing is answered while muted, and nothing waits to play when you unmute.

### Limits

Under "More settings" in the section:

- "Listen again after": how long it holds back after you last spoke or typed (20 seconds by default).
- "Answers in a minute" and "Answers in 10 minutes": past these (6 and 30 by default), it pauses until the time has passed.
- "End by itself after": it ends when you have not stepped in for this long (60 minutes by default), so that it does not run all night. "Off" keeps it on until you end it.
- "Answer greetings in a quiet room": when the room has been quiet for 10 seconds and one person speaks, it may answer a greeting without your name. Off by default.

It also stops by itself when the service fails three times in a row, when listening stops, or when its answers come back on the listening device.

## Privacy

- What is sent: the call names and the note on your situation that you set, and the recent speech around you as text written by the speech recognition (the newest words and up to 12 earlier lines). That speech can include talk between other people that the proxy did not answer, from the last minute. No audio is sent, and nothing from your microphone. The service you chose handles what it receives under its own terms.
- What is kept: the "Proxy transcript" at the end of the section shows what was heard and answered in this session. It stays in memory only and is gone when you press "Clear" or close ASTAROT; "Copy" puts it on your clipboard. "Clear" empties only the transcript: the recent lines kept for the service stay until the proxy conversation ends or ASTAROT closes, and may go with later requests until then. No audio is kept, and none of it goes to ASTAROT's logs. Listening itself works as usual: with "Auto save message logs" on, what it hears is saved in the message log, and "Clear" does not remove it.
- The people around you did not agree to this. Use it where people know they may be talking to an AI, and turn it off where they would not expect it. For all external connections and stored data in ASTAROT, see [Privacy](../guide/privacy).

## Troubleshooting

- **Start stays greyed out.** Read the list under it: each line says what is missing, and the lines for other pages have a button to that page.
- **It never answers.** Check that people say one of your call names as the speech recognition writes it, and add other spellings or readings to "Call names".
- **It stopped with "The answers came back on the listening device".** The device ASTAROT listens on is the virtual cable the answers play into. Choose another device for listening.
- **It stopped because the service failed three times in a row.** Check that the local server is running, the model name, and the OpenAI key.
