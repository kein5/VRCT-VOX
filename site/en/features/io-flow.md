# Inputs and outputs

Choose which inputs to send to the VRChat chatbox and VR subtitles. You can save these choices as a plan.

## Manage a plan in the control panel

Open **Inputs and outputs** and choose **Duplicate plan**. Name the copy, choose a language preset and select which inputs can reach the VRChat chatbox or VR subtitles. **Save plan** leaves the current conversation running.

Check the destinations and the memory estimates. **Stop all and apply** turns off the six switches and stops Talk AI. Turn on the features you want to use. The device's output settings still apply. To go back, select **Default** and apply it. Your copies stay in the list.

You can also press **Stop all** above the log in VR.

## Save text, subtitles or speech

In a copy, select the input and format under **Save copies to files**. TXT saves the original text. SRT saves the original subtitles or the first translation. WAV saves speech before voice conversion. WAV for typed messages excludes Talk AI proxy replies. Turn on text to speech for WAV.

Save and apply the plan. Enter the full path to an existing folder and press **Check destination folder**. Check the resolved path. If it points to the folder you want, press **Start saving the selected outputs**. Muting the app leaves saving on. TXT and SRT still save any text that arrives. Muting cancels speech synthesis, so no new speech goes to WAV until you unmute. Press **Stop saving** on the desktop or in VR to keep using the device without saving.

Choose a drive that supports hard links. Otherwise, files keep their .part suffix and the app reports them as incomplete. After you stop saving, wait for the save to finish before closing the app or disconnecting the drive. The app still needs to write the last data and finish the files.

The desktop and VR show the numbers of saves still in progress and recent saves that finished. Check the number before disconnecting the drive. In **Inputs and outputs** on the desktop, note any missing data times and file locations before choosing **Dismiss reviewed warnings for completed saves**. Starting another save keeps these warnings. Closing the app clears them.

Keep the folder in place until saving finishes. If the folder moves while the app finishes a file, check **Inputs and outputs** on the desktop for the last known path or file name. If only the name appears, search for it in your file manager. The app does not track files moved after the check.

Before adding file outputs to a plan you use with an older version, duplicate it and edit the copy. If you already changed the original, clear all file outputs and save the plan again in this version. This restores the format older versions can read.

If the folder fills up, check the file name and the time of the gap. To find unfinished files after a restart, apply the plan again, enter the folder and press **Find unfinished files in this folder**. On Linux, the app keeps temporary files in a private subfolder named `.astarot-parts-<UID>`, where `<UID>` is your user number. It also looks for older files directly in the selected folder if it can list that folder. If the app cannot check the private subfolder, it warns you and still lists any older files it finds. Keep a copy of the .part file before trying to recover it.

If someone renames the private subfolder, the search misses its files. Even if the search finds nothing, ask whoever renamed the folder for its new location. Enter that folder as the destination and run the search again to find its `.part` files.

The search lists up to 64 files in total. On Linux, it checks the private subfolder first. If it finds 64 files there, it skips the selected folder without a warning. To check both locations yourself, show hidden files in your file manager. Look for names starting with `astarot-` and ending in `.part` in both `.astarot-parts-<UID>` and the selected folder itself. On Windows, check the selected folder directly.

## Share a plan

Enter the full path to a new .json file. Choose **Preview shared settings**, review the contents and press **Check destination folder**. Check the resolved path before you press **Save as a new JSON file**. The file leaves out the plan name, device names, folder, keys and conversations. If export fails, a partial file may remain. Choose a new file name and export again before sharing.

To receive a plan, enter the path to the shared file and choose **Import as a stopped copy**. Check the devices and models on this computer before applying the copy. Importing starts nothing.

## Earlier versions

> **0.9.0** Open Inputs and outputs on the control panel in the system tray. The animated diagram, desktop route overlay and VR routes window are unavailable.

The steps and screenshots below are for 0.8.0 unless marked otherwise.

See, as a graph, where your voice and your chat go with the current settings. For your latest speech and chat, it also shows how long each step took. Every time is in ms (milliseconds).

It only shows things. It changes no setting and no audio route.

## What you need

Open ASTAROT. To see a measured route, send a chat message or use microphone input.

## Steps

### See it on the main screen

Press "Inputs and outputs" in the bar at the top of the main screen. A panel opens above the conversation log. Press the button again, or "Close", to close it.

![The "Inputs and outputs" panel: lines run from your voice and chat on the left, through translation and speech, to the outputs on the right](/screenshots/en/io-flow.webp)

Inputs are on the left, the steps in the middle and the outputs on the right, joined by lines. Lines from your voice are blue, lines from chat purple.

- Each step shows its setting and time (for example, Translation Japanese → English, 212 ms).
- Text to speech and the voice changer are shared by voice and chat. A line also runs from your microphone straight into the voice changer.
- Each output shows the latest time from each input, and what it does: what the chatbox gets (the original, the translation or both), and whether the voice VRChat hears is converted.
- Outputs not in use are dashed boxes with no line into them. The reasons are listed under the graph (for example, off in the settings, TTS is off).
- The lines your latest message took are lit. When a new message arrives, a light runs along them once.
- When VRChat uses your microphone directly, without going through ASTAROT, a dotted line runs from the microphone.

Under the graph, a timeline for each of your voice and chat shows the latest message's steps as bars, with recent totals and their median.

While the microphone is off, the graph still shows where your voice would go once it is on. In a narrow window the graph scrolls sideways.

The panel also shows the GPU memory (VRAM) in use: what ASTAROT uses, split into speech recognition and speech, the voice changer, and the rest (translation, chat reading, the screens), beside the whole GPU's use. It is read every 2 seconds, only while the panel is open.

#### What the times mean

| Item | Meaning |
|---|---|
| Speech recognition | How long recognizing the cut-out speech took. Shown only without realtime speech recognition. |
| Waiting | From receiving the realtime recognition result to starting on it |
| Translation | How long translation took |
| Handing to outputs | From the end of translation until the message was handed to the chatbox, captions and the rest |
| Chatbox | When the message was sent to VRChat |
| Speech synthesis | The part of the way to the first sound spent making the voice, on its own row before "Text to speech". |
| Text to speech | When the first sound of speech was played. Through the voice changer, when it began going to the voice changer. |
| Voice changer (guide) | The voice changer's round trip: the recent median, not this message's own time |

#### Where the count starts

Times count from a point that depends on the input. The panel says which.

- A chat counts from when the app accepted it.
- Realtime speech recognition counts from its final result. The app does not know when you stopped speaking, so the time from then to the final result is not included.
- Other speech recognition counts from the start of recognition.

### Show it on the desktop

Under Settings → "Captions and VR" → "Desktop caption overlay", turn on "Show inputs and outputs on the desktop". Where your latest inputs went, and how long each step took, appear to the left of the captions: the input, translation and the outputs, joined by arrows. It works with the captions turned off too.

![Inputs and outputs at the lower left of the screen, with captions on the right](/screenshots/en/flow-on-screen.webp)

The background is a drawing for this page.

- "Inputs shown on the desktop" picks 1 to 3 inputs. It starts at 1.
- While the voice changer runs, its round trip is shown as well.
- Like the captions, you can click through it to the window underneath, and it never takes keyboard input away from that window. It works where the desktop caption overlay works.

### In VR

With the VR UI on, press "Inputs and outputs" on the wrist launcher to open its window. It shows the same graph as the main screen and the times of your newest input. VR cannot scroll, so the boxes show only names and times.

![The "Inputs and outputs" window in VR](/screenshots/en/vr-io-flow.webp)

### What is kept

The times are used only inside the app. They are not written to a file or sent anywhere. Only the recent ones are kept, and they are gone when the app closes.

::: details What has been checked
- On Windows 11, with a development build, sending a chat showed its times in the panel and on the desktop. Translation and sending to VRChat were off.
- That the time of speech is added to its message was checked by an automated test with a test speech server.
- Microphone speech, the voice changer and the view in VR have not been checked on real hardware yet. The VR window was checked on a test page of the same size.
:::

## Check that it works

Send a message, then check the highlighted route and the latest timings under the graph.

## Troubleshooting

If an output has no line into it, check the reason shown under the graph.
