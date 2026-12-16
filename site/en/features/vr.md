# Captions and VR

> **0.9.0** Open Settings → "Captions and VR". If "Where" is set to "VR" and desktop captions are off, expand "More settings" to find "Show captions on the desktop".
>
> The wrist launcher can toggle or recall the log. Desktop captions work on Windows, X11 and Wayland with layer shell (including KDE Plasma 6). No GDK setting is needed. Ctrl shortcuts, dragging, route displays, other VR windows and the desktop log are unavailable.

The steps and screenshots below are for 0.8.0 unless marked otherwise.

You can read translations and captions inside VR or on top of your desktop. The settings are under Settings → "Captions and VR".



| Feature | Use it to | Needs |
|---|---|---|
| Caption overlay | show captions in your VR view | SteamVR |
| Desktop caption overlay | show captions above VRChat when you play without a headset | Windows or Linux (AppImage) |
| VR UI (0.8.0) | control ASTAROT inside VR | SteamVR |

## What you need

Use the table above to check what you need for the display you want to use.

## Steps

### Show captions in VR (caption overlay)

Turn on "Caption overlay" in "Quick settings" at the top right of the main screen to show translations and captions in your VR view. It comes from upstream VRCT.

![Settings → Captions and VR](/screenshots/en/vr.webp)

- Switch between "Single line" and "Multiple lines". "Single line" shows only what is heard in the game audio; "Multiple lines" also shows what you say and what chat reading finds.
- Adjust position and rotation, opacity, size, display time and fade-out time.
- Under "Tracker", choose whether the captions follow the HMD (your headset), the left hand or the right hand.
- "Send sample text to the caption overlay" shows how it looks.
- "Show only translated messages" hides the original text and shows only the translation.

### Show captions over the screen (desktop caption overlay)

Turn on "Show captions on the desktop" under Settings → "Captions and VR" → "Desktop caption overlay". The lines of the message log are drawn above other windows.

![Captions at the bottom of the screen. Two other speakers are marked A and B, and your own words are blue](/screenshots/en/captions-on-screen.webp)

The background is a drawing for this page. In use, the captions sit above whatever is on your screen, such as VRChat.

![The desktop caption overlay section of Settings → Captions and VR](/screenshots/en/desktop-captions.webp)

- Your own words (microphone or typing) are blue and the other side's (speakers or chat reading) are purple, the same colours as the message log. The coloured bar beside each line sits at the right for your own words and at the left for the other side.
- When [telling speakers apart](transcription#tell-speakers-apart) is in use, a game audio caption starts with a letter for who spoke (A, B, …) and each person gets their own colour (purple, amber, green, rose, then the same colours again from the fifth person).
- You can click through the captions to the window underneath, and they never take keyboard input away from it.
- You can change where they appear (bottom or top of the screen), the text size, the display duration and how dark the background is.
- Hold Ctrl and drag the captions to move them anywhere. While Ctrl is held, a frame shows the area of the captions. They stay where you put them the next time you start the app.
- Point at the captions, hold Ctrl and press "+" or "-" to change the text size. At other times Ctrl and "+" or "-" go to your other apps as usual.
- "Reset the caption position and text size" puts both back. Choosing an edge again in "Where the captions appear" also moves them back to that edge.
- Until you move them, they appear on the monitor that holds ASTAROT's main window.
- "Show only translated messages" applies to these captions too.
- Next to the captions, you can also show where your inputs went and how long they took. See [Inputs and outputs](io-flow#show-it-on-the-desktop).
- They do not appear above an app in exclusive full screen (a mode in which the app takes over the whole display). VRChat's full screen is a borderless window, so they do appear there.
- On Linux they work when you start the AppImage, also on a Wayland desktop, where the app runs through XWayland. Start the tar.gz with `GDK_BACKEND=x11`; without it the app runs on native Wayland and the section is not shown.

### Use ASTAROT in VR (VR UI)

Turn on "Show the VR UI" under Settings → "Captions and VR". It shows a launcher on your wrist (a row of buttons) and windows in VR. From there you can turn features and routes on and off (including per-route switches and TTS/RVC volume presets in the "Routes" window under "More windows") and open the log, languages and settings. It works separately from the caption overlay. It comes from upstream VRCT.

The VR UI used to be on the Experimental page. If you had it on in an earlier version, it stays on.

If you lose the launcher, press "Reset the launcher position and size" on the same page; it returns to your left wrist. The button shows while the VR UI is on.

::: details What was checked
- On Linux, an automated test on a test X11 screen (no window manager) checked that the caption window appears without a window manager handling it and shows a sent line. Its place above VRChat in full screen on KDE Plasma, and transparency on an NVIDIA GPU, have not been checked yet.
- The desktop caption overlay was checked on Windows 11 above VRChat, both windowed and full screen, with test lines. Captions recognized from game audio were seen in the overlay without VRChat running. Microphone captions were not checked.
- On Linux, the VR UI has only been checked against a simulated SteamVR, not with a real headset.
- The caption overlay and the VR UI have not been tested in depth in ASTAROT.
:::

## Check that it works

For the VR overlay, send sample text. For the desktop overlay, check that a new line in the conversation log appears above the other windows.

## Troubleshooting

If captions are missing, check that the matching overlay is enabled and that you are using a supported environment.
