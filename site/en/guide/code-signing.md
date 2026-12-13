# Code signing policy

Free code signing provided by [SignPath.io](https://signpath.io), certificate by [SignPath Foundation](https://signpath.org).

The Windows releases published so far are not code-signed. Until signed releases are out, SmartScreen warns on first launch, as [Install](./install#windows) describes.

## What is signed

Only binaries built by this project's GitHub Actions release pipeline from the public repository ([github.com/kein5/astarot](https://github.com/kein5/astarot)) are submitted for signing. Locally built binaries are never signed. Binaries of upstream open-source projects included in the installer (such as the ONNX Runtime libraries) are not signed with this certificate.

## Team roles

- Authors and reviewers: the repository maintainers
- Approvers: [kein5](https://github.com/kein5) (repository owner)

## Privacy policy

ASTAROT runs on your PC. It does not transfer your information to other networked systems unless you specifically request it: for example, when you use an online translation, AI or speech recognition service with your own API key, when you agree to download a model, or when you choose to send usage data. There are two exceptions: the update check at start, which you can turn off, and on Windows with 0.8.x the connections of WebView2, a component from Microsoft. Both are described below. [What is sent outside](./privacy#what-is-sent-outside) lists what each feature sends and where.

### Usage data

Usage data goes to the developers only if you choose to send it. Before anything is sent, the app shows a notice of what would be sent. Nothing is sent until you choose "Send" there, or turn on "Send usage data" under Settings → "Advanced". Choosing not to send keeps it off. "Decide later" sends nothing and asks again at the next start.

Usage data is a note that the app started, or the kind of an error (its error code). Each carries the app version, the OS and its version, the display language and your PC's hardware. The text and audio of conversations are never sent. [Usage data](./privacy#usage-data) on the Privacy page lists every field.

To stop sending, turn off "Send usage data". Starting the app with the environment variable `ASTAROT_TELEMETRY` set to `off` sends nothing, whatever the setting says.

### Update check

At start, the app asks GitHub, through the developers' server on Cloudflare, whether a new version is out. The request holds no conversation, voice or settings. Turn it off with "Check for updates at start" under Settings → "Updater". Copies installed with deb or rpm never check.

### Components from other projects

On Windows, 0.8.x draws its window with a component from Microsoft (WebView2), which connects to Microsoft's servers for its own safety checks and updates. The app's settings cannot stop it. The new interface that ASTAROT draws by itself, from 0.9.0, does not use WebView2. If you download "ONNX Runtime · DirectML", its license says DirectML may collect information about you and your use of it and send it to Microsoft. [What is sent outside](./privacy#what-is-sent-outside) has the details.
