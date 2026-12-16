---
route: talk-ai
---

# Talk AI

In builds with the experimental Talk AI switch, open Settings → Experimental and turn on Talk AI. If Experimental is missing, select More pages. This adds the Talk AI page and a separate switch for proxy conversation. Neither switch starts a conversation. Turning Talk AI off ends either kind of conversation.

- **Direct conversation.** ASTAROT sends your microphone audio and instructions to the service you choose. Sharing screen images requires separate consent.
- **Proxy conversation.** ASTAROT sends the service a transcript of recent speech around you, along with the names you answer to and your note. It sends no microphone audio or screen images.

Charges depend on your plan with the service.

## Start a conversation in builds with the Talk AI switch

1. Open Settings → Talk AI. Under "AI service", choose a service and enter the API key or server address it requires. For Gemini Live, enter the model name too.
2. Under "Conversation use", select "Game", "Stream" or "Game and stream".
3. Choose a device under "Game output" or "Stream output". If you selected both uses, choose a device for each. Both default to "System output (local)".
4. Select "Start conversation". Check the service address and the device for each use. If you chose a virtual microphone, other people may hear the answers and you cannot share your screen. Select "Share answers through the selected virtual mics" to confirm.
5. Select "Agree and start". To end the conversation, select "End conversation" on the band at the top of the window.

### Show the AI's avatar

Before starting the conversation, go to "The AI's avatar" and select "Choose a VRM file". Choose a model you have permission to use and turn on "Show the AI's avatar during a conversation".

### Share your screen

1. Choose a service that accepts images and use local outputs for all answers. For vLLM-Omni, turn on "Allow screen sharing with this server" if the model accepts images.
2. Start the conversation as described above. Once connected, go to "Screen sharing", choose "Screen to show" and select "Start screen sharing".
3. Check the destination, source, interval and picture size. Select "Agree and share". If your system asks, choose the window or monitor to share.

Cancelling the system picker or stopping screen sharing ends the conversation.

### Review a reply for VRChat

In a direct Gemini Live conversation with local playback, share the VRChat window. On Wayland, choose that window each time. Images go out while you speak. You can separately allow large scene changes during silence after the first image. Stopping sharing ends the conversation.

1. On the Talk AI page, check the local OSC address, port and notification sound. Allow OSC for this conversation. Leave chatbox sending enabled in VRChat settings.
2. Select "Request a draft for my next question" and ask for a short reply. Check the text for private details. Discard it, or edit it and review the result.
3. Select "Send this message to VRChat" within a minute of the draft appearing. A successful send means the computer wrote a UDP packet. Check VRChat for the message. ASTAROT never retries automatically.

## Earlier versions

Version 0.9.0 has neither feature. The rest of this page describes version 0.8.0.

Talk with an AI by voice, and optionally show it your screen so you can ask about what you are looking at or have it describe the screen to you. The settings are under Settings → "Talk AI". ASTAROT does not run a conversation model inside the app: you connect to OpenAI Realtime, Gemini Live or a vLLM-Omni server that you run yourself.

To have the AI answer people who call you by name in VRChat while you are away or busy, see [Proxy conversation](./talk-ai-proxy).

## What you need

- **A microphone and an output device.** Your microphone's voice goes to the partner you choose, and the AI's spoken answer plays on the device chosen under "Where the answer plays" (your speakers or headphones, or the virtual microphone if you want others in VRChat to hear it).
- **One conversation partner:**
  - **OpenAI Realtime** ("API (cloud)"), with an "OpenAI API key" billed to its account. Kept apart from the OpenAI key for translation.
  - **Gemini Live** ("API (cloud)"), with a "Gemini API key" and a "Gemini Live model" (the name of a Gemini model that supports the Live API). ASTAROT connects straight from your PC with your key; Google intends this API for connections from a server, so keep your key to yourself.
  - **vLLM-Omni** ("Local (your own server)"), running on your PC or in your LAN (`ws://` or `wss://`). You set up the server and its model yourself; ASTAROT downloads neither.

## Steps

### Choose whom you talk with

1. Open Settings → "Talk AI" and open the "Who you talk with" fold.
2. On the card of the partner you want to use, enter what it needs:
   - For **OpenAI Realtime**, paste your "OpenAI API key".
   - For **Gemini Live**, paste your "Gemini API key" and enter the model name in "Gemini Live model".
   - For **vLLM-Omni**, check "Server address" and press "Check connection" to confirm that the server answers (nothing is contacted until you press it). Turn on "Show this server the screen" only when the model on your server accepts images, such as Qwen3-Omni.
3. Press "Choose this partner" on that card.
4. Open "Voice and behavior" if you want to choose the "Voice" the AI answers in or write short "Instructions" (up to 1,000 characters, sent at every start).

### Start and end a conversation

1. Under "Conversation" at the top of Settings → "Talk AI", check "Talk with" and choose "Where the answer plays". The Talk AI refuses a microphone that would hear its own answer, such as the recording end of the virtual cable that the answer plays into.
2. Press "Start conversation". A confirmation screen shows what is sent, where it goes and how to stop. Nothing is sent until you agree. No hotkey starts a conversation.
3. Speak into your microphone. With vLLM-Omni, press "Done speaking" (or its hotkey) when you finish a turn.
4. While a conversation is open, a band at the top of the main and settings windows shows what is being sent. When no ASTAROT window is on screen, a small pill at the top right of the screen shows it too and ends the conversation with one press.
5. To stop the current spoken answer without ending the conversation, press "Stop the answer" in the tray's control panel (or use the "Stop the Talk AI answer" hotkey). "Mute ASTAROT's audio output" also silences an answer played into the virtual microphone while keeping the conversation open.
6. To end the conversation, press "End conversation" on the Talk AI page, on the top band, in the control panel or on the screen-corner pill, choose "End Talk AI" in the tray menu, or press the "End the Talk AI conversation" hotkey ([Quick Chat and hotkeys](./quick-chat#hotkeys)).

To change the service, or the screen interval, picture size or picture detail, end the conversation first.

### Share your screen (optional)

You can show your screen to OpenAI Realtime, Gemini Live, or a vLLM-Omni server with "Show this server the screen" turned on.

1. Before you start the conversation, set "Interval", "Picture size" and "Picture detail" under "Screen sharing" → "More settings". These three settings cannot be changed while a conversation is open. A shorter interval notices changes sooner, at higher cost and data use.
2. Start a conversation.
3. Under "Screen sharing", choose "Screen to show" (the VRChat window, the headset view or the primary monitor; on Wayland, the desktop's screen picker chooses the window or monitor).
4. Press "Start screen sharing" and agree on the confirmation screen. Each share asks for your consent before any picture leaves your PC.
5. Press "Stop sharing (ends the conversation)" to stop sending pictures; stopping screen sharing ends the conversation too.

### Show the AI's avatar (optional)

Open "The AI's avatar" fold on the Talk AI page to show your conversation partner as a `.vrm` model (VRM 0.x or 1.0, up to 256 MB, with textures embedded in the file) in the bottom-right or bottom-left corner of the screen during a conversation.

- Turn on "Show the AI's avatar during a conversation", choose a "VRM file", and pick "Where it stands" and "Size". Check the model's terms before using it.
- Its face and mouth follow the emoji in the answer's words and the loudness and pitch of the answer's voice. Pointer presses pass through the avatar to the window underneath.
- The VRM file is read on your PC only and sent nowhere. The avatar appears on the PC screen only, not in VR and not during a [proxy conversation](./talk-ai-proxy).

## Answer for you while away (proxy conversation)

While you are away from your desk or busy, an experimental mode lets the Talk AI listen to the game audio's captions and answer people who call you by name in VRChat through text to speech. Set it up separately: see [Proxy conversation](./talk-ai-proxy).

## Privacy

- Starting a conversation sends your microphone's voice (and your "Instructions") to the service or server you chose until you end the conversation. Pictures of your screen are sent only after you start screen sharing and agree to its separate confirmation.
- API keys for OpenAI Realtime and Gemini Live are stored in your operating system's credential store, separate from the keys for translation and speech recognition. ASTAROT does not write the conversation's words or voice to its logs.
- For the full list of external connections and stored data, see [Privacy](../guide/privacy).

## Troubleshooting

- **"Start conversation" cannot be pressed.** Open "Who you talk with" and check that a partner is chosen, with an API key set (or a model named too, for Gemini Live) or a valid `ws://` / `wss://` address on your PC or LAN for vLLM-Omni.
- **The microphone is refused.** Choose a microphone that does not pick up the device chosen under "Where the answer plays" (for example, do not choose `CABLE Output` when the answer plays into `CABLE Input`).
- **The AI's avatar does not appear.** Check the message in "The AI's avatar": the file must end in `.vrm`, keep its images inside the `.vrm` file (up to 8192 px on a side) and be 256 MB or smaller. Turning "Show the AI's avatar during a conversation" off and on opens the window again.
