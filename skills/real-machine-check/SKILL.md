---
name: real-machine-check
description: Steps for checking ASTAROT on a real Windows PC after a beta or stable release is published. Covers installing, updating, carrying over data, the settings screen and the update channels. Use when checking, after a release, the installer and its SHA-256, the installed files and the registry, the migration from an older version and the carry-over of user data, the update channels with the SERGULATH CLI or the settings screen by eye with cua-driver. Use the e2e skill for Linux acceptance tests and the full SERGULATH E2E suite of 26 tests, and the release skill for creating and publishing the release draft.
---

# Steps for checking on a real Windows PC

After a beta or a stable release is published, these steps check the following on a real Windows PC: installing the release files, carrying over existing data, the migration at first start, the update channels and how the settings screen works. They connect the post-release checks of the release steps ([skills/release/SKILL.md](../release/SKILL.md) and [docs/internals/release-candidates.md](../../docs/internals/release-candidates.md)) with the E2E tests ([skills/e2e/SKILL.md](../e2e/SKILL.md)).

## 1. Checks before you start and avoiding conflicts

Before you touch the real PC, always finish the three steps below.

1. **Check that no other session is using the PC**: check that no other session or person is operating the same real Windows PC at the same time. Two sessions do not touch the real PC at the same time (to prevent conflicts over the installer's mutex against running twice and over starting the app, and sessions fighting over the screen). If another session has work that comes before or after yours, divide in advance the part you take over and the part you leave to the other session, and state it in your completion report.
2. **Identify the build**: note the version you check (for example, `0.7.0-beta.1`), the SHA of the commit it was built from and the URL of the release files (the tag page on GitHub Releases).
3. **Keep a copy and measure a baseline before installing**: before you run the installer, save a copy of the `config.json` in the current settings folder to a separate working folder, then measure and note the counts and total size (in bytes) of the three items below.
   - `config.json` (its size, the current `NEWEST_SAVING_VERSION`, the UI language setting and whether `secrets.json` exists)
   - The number of files and total bytes under `downloaded_models`
   - The number of files and total bytes under `vc_runtimes`

## 2. Getting the installer, checking its hash and installing silently

1. Download the installer of the release (`ASTAROT_setup.exe`) and `SHA256SUMS-windows` from GitHub Releases to a working folder.
2. Compute the SHA-256 of the downloaded `ASTAROT_setup.exe`, and check that it matches its line in `SHA256SUMS-windows`. If it does not match, do not run the file. Stop at once and report it.
3. If ASTAROT is running, make sure it has exited. Then run the silent install (`/S`, plus options such as `/UPDATE` as needed when you check an update), and note the exit code of the process.
   - Treat exit code `0` as success.
   - Exit code `2` means that the guard against running twice stopped the installer because another installer was running at the same time. Find out what it conflicted with, then try again.
   - Record any other nonzero exit code as a failure, and do not go further.

## 3. Checking the installed files, the registry and the shortcuts

After the install finishes, check the following by measuring it.

- **The executable's name and version**: `astarot.exe` is in the install folder (by default `%LOCALAPPDATA%\ASTAROT`), and its file version (`FileVersion` / `ProductVersion`) matches the version you check.
- **No executable of the old version left**: no executable under the old name (such as `vrct-vox.exe`) remains in the install folder.
- **Migration of the registry** (the uninstall information and the HKCU key)
  - Uninstall information: `DisplayName`, `DisplayVersion`, `InstallLocation` and `UninstallString` under `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\ASTAROT` point to the version you check (this includes checking the migration from the old key `...\Uninstall\VRCT-VOX`).
  - The app's HKCU key: `HKCU\Software\kein5\ASTAROT` (its migration from the old `HKCU\Software\kein5\VRCT-VOX` and its values) is as expected.
- **Where the shortcuts point**: the target (`TargetPath`) of the ASTAROT shortcuts (`.lnk`) in the Start menu and on the desktop is the new `astarot.exe`.

## 4. Checking that user data carries over

Compare the baseline you noted before installing with the values you measure after installing.

- `downloaded_models`: the difference in the number of files and in the total bytes is zero.
- `vc_runtimes`: the difference in the number of files and in the total bytes is zero.
- `config.json`: compared with the copy from before installing, no existing setting value is lost (migrated items that change after the first start, such as `NEWEST_SAVING_VERSION`, are checked in the next section).

Do not write "unchanged" for the number of files or the total bytes. Record the values measured before and after installing side by side.

## 5. Checking the migration at first start

Start `astarot.exe` and check the settings window, migration and errors. Open the control panel from the tray.

- **The saved version is updated**: `NEWEST_SAVING_VERSION` in `config.json` has been updated to the version you check (or stays at the newer version when a newer beta already saved the file).
- **Check the error log**: check whether `error.log` exists in the log folder. If it exists, read its contents and timestamps, and record whether the errors come from this start or from an old log.
- **The UI language carries over**: the UI language set before installing (Japanese, English and so on) stays the same after the first start.
- **When to check the copy of the credentials**: copying the credential entries to the new name in the OS credential store (the migration of ADR-013 / ADR-014) applies only where `secrets.json` exists in the settings folder. Without `secrets.json` in the settings folder, ASTAROT by design does not read from or migrate to the OS store at all, so record this item as **not applicable** and do not count it as a failure.

### Archived WebView2 procedure for 0.8.x only

CPUI does not load WebView2. Skip this section for 0.9.0 and later.

These steps repeat the measurement in [WebView2 network traffic](../../docs/spec/external-interfaces.md#webview2-network-traffic): the installed app runs for 150 seconds with an empty WebView2 data folder while WebView2 writes its net log. Run them in a new PowerShell window and close it at the end: the variables that step 2 sets then exist only in that window, and any values your own environment gives them stay as they were.

1. Read the WebView2 Runtime's version. Microsoft documents it as the `pv` value under these keys: the first holds a per-machine install and the second a per-user one, so at least one of them answers.

   ```powershell
   $runtime = '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
   (Get-ItemProperty "HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\$runtime" -ErrorAction SilentlyContinue).pv
   (Get-ItemProperty "HKCU:\Software\Microsoft\EdgeUpdate\Clients\$runtime" -ErrorAction SilentlyContinue).pv
   ```

2. Quit ASTAROT. Make a working folder whose path has no spaces, with empty folders for the settings and the WebView2 data, and start the installed app with the net log on.

   ```powershell
   $d = "C:\astarot-netlog\$(Get-Date -Format yyyyMMdd-HHmm)"
   New-Item -ItemType Directory -Force "$d\state", "$d\webview" | Out-Null
   $env:ASTAROT_CONFIG_DIR = "$d\state"
   $env:WEBVIEW2_USER_DATA_FOLDER = "$d\webview"
   $env:ASTAROT_TELEMETRY = "off"
   $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--log-net-log=$d\netlog.json"
   & "$env:LOCALAPPDATA\ASTAROT\astarot.exe"
   ```

   - `WEBVIEW2_USER_DATA_FOLDER` takes the place of the folder the app passes, so WebView2 starts from an empty folder and the user's own WebView2 data stays as it is. `ASTAROT_CONFIG_DIR` does the same for the settings and the logs. [Start the Windows package before publishing](../../docs/internals/release-candidates.md#start-the-windows-package-before-publishing) separates the two folders the same way.
   - WebView2 appends `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` after the app's own arguments, so `--disable-background-networking` stays on. The value is one string of arguments, which is why the path must not contain spaces.
   - `ASTAROT_TELEMETRY=off` keeps the app from sending usage data while it runs with the empty settings.

3. Leave the app for 150 seconds without typing or audio. Then quit it with Quit in the tray icon's menu, so that WebView2 finishes the file.
4. Check the file and list the requests. After the first line, which holds the constants, each line of the file holds one event, and the start of a request (`URL_REQUEST_START_JOB`) carries its URL and its time. The commands below count the requests by host, list the component update checks with the seconds since the first event and their paths, and keep every request in `requests.csv`. A file that is missing, empty or without request events means the measurement failed, not that nothing was sent: the commands then stop with an error, and you start again from step 2.

   ```powershell
   $file = "$d\netlog.json"
   $log = @(if (Test-Path $file) { Get-Content $file })
   $start = if ($log.Count -gt 2) { [regex]::Match($log[0], '"URL_REQUEST_START_JOB":(\d+)').Groups[1].Value }
   $requests = @(if ($start) {
     $t0 = [long][regex]::Match($log[2], '"time":"(\d+)"').Groups[1].Value
     $log | ForEach-Object {
       if ($_ -match ('"type":' + $start + '},?$') -and $_ -match '"url":"([^"]+)"') {
         $url = [uri]$Matches[1]
         $null = $_ -match '"time":"(\d+)"'
         [pscustomobject]@{ Seconds = [math]::Round(([long]$Matches[1] - $t0) / 1000, 1); Host = $url.Host; Path = $url.AbsolutePath }
       }
     }
   })
   if ($requests.Count -eq 0) {
     Write-Error "No requests in $file (missing, empty or without request events): the measurement failed."
   } else {
     $requests | Export-Csv "$d\requests.csv" -NoTypeInformation
     $requests | Group-Object Host | Sort-Object Count -Descending | Format-Table Count, Name
     $requests | Where-Object Path -like '/componentupdater/*' | Format-Table Seconds, Host, Path
   }
   ```

5. Compare the results with the table in [WebView2 network traffic](../../docs/spec/external-interfaces.md#webview2-network-traffic). `config.edge.skype.com` should be absent. The component update checks are the `/componentupdater/` requests to `edge.microsoft.com` (the host also serves other requests), and they should come only a few times in the first seconds. If `config.edge.skype.com` appears, or update checks come later in the 150 seconds, the switch no longer works: write it under "Remaining concerns and defects" in the report. Either way, put the Runtime version, the counts by host and the rows of the update checks in the report. Keep `netlog.json` and `requests.csv` in the working folder and do not attach them to public text, because they list every address WebView2 reached. After a measurement on a new major version, a pull request replaces 158 above and the results in the spec.

## 6. Checking the update channels (SERGULATH CLI)

Check what the update channels serve with the SERGULATH CLI, not only by what the app shows.

```sh
sergulath upgrade channel --channel beta --from-version <baseline version to compare against>
sergulath upgrade channel --channel stable --from-version <baseline version to compare against>
```

- Record the `version` that the `latest.json` of both `beta` and `stable` returns, and the `newer` result (the exit code and the JSON output), with the measured values.
- Right after a beta is published, check that `beta` returns the new beta and that `stable` stays at the existing stable release.

## 7. Checking the settings screen by eye (`cua-driver`)

Operate the settings screen and check it by eye with `cua-driver`.

- Use the normal desktop session for these checks.
- **How to make the check items for the main features of the version**: from the release notes of the version you publish (the changes for users that start with `##`), pick about 3 to 5 items in advance that you check by operating the screen on the real PC, and make a checklist of them.
  - Examples (the 0.7.0 series):
    - Switching the theme (the presets and Custom), saving it and keeping it after a restart
    - Being able to choose "Original text" in "Text to speech (TTS)" → "More settings" → "Realtime microphone speech"
    - Checking that the card for adding an API in "Speech recognition (ASR)" shows and saves
  - Include in the checks the persistence of settings, which you cannot tell from only opening the screen (whether a value stays after you save it and restart the app).
- If you take screenshots, leave in the report the path where they are saved or what you checked as evidence.

## 8. Setting apart the items that need a person wearing the headset

Set apart from the automated and remote checks on the real PC the items that cannot be checked unless a person actually wears the headset, such as how the VR UI looks in the field of view, how readable the subtitles are and operating the launcher or hand tracking while wearing it.

- Always write **not done** for an item that was not done. Do not fill it with guesses or phrases such as "looks fine".
- At the end of the report, list the items that a maintainer checks while wearing the headset (the feature, what to check and the screens or overlays to look at).

## 9. The form of the report

When you finish the checks, report in the format below. Keep clearly apart **pass or fail** for each item with the measured values behind it, **not applicable** and **not done**. When you post the report to a public issue or pull request, do not include personal names that identify the owner of the PC, or secrets.

```markdown
## Results of the check on a real Windows PC (ASTAROT <version>)

- Date and time: YYYY-MM-DD HH:MM JST
- Build: ASTAROT <version> (commit `<short SHA>`, `ASTAROT_setup.exe`)
- Environment: Windows <OS name and build number> (leave out information that identifies a person)
- Scope and handover: done in this session = <scope> / left to another session or a maintainer = <scope>

| Area | Item | Status | Evidence (measured values, reason) |
|---|---|---|---|
| Install | SHA-256 check of the installer | pass / fail | The computed value matches `SHA256SUMS-windows` (first 8 digits `xxxxxxxx`) |
| Install | Exit code of the silent install | pass / fail | `exit 0` |
| Installed files | Executable name and version, removal of the old executable | pass / fail | `astarot.exe` (`<version>`) present, no `vrct-vox.exe` |
| Installed files | Registry migration (Uninstall / HKCU) | pass / fail | `DisplayVersion=<version>`, old key migrated |
| Installed files | Shortcut targets | pass / fail | `astarot.exe` in both the Start menu and on the desktop |
| Carry-over | `downloaded_models` count and size | pass / fail | Before: N files / X bytes → after: N files / X bytes (difference 0) |
| Carry-over | `vc_runtimes` count and size | pass / fail | Before: N files / X bytes → after: N files / X bytes (difference 0) |
| Carry-over | `config.json` settings carried over | pass / fail | Existing settings kept, compared with the copy |
| First start | `NEWEST_SAVING_VERSION`, `error.log`, UI language | pass / fail | `NEWEST_SAVING_VERSION=<version>`, no `error.log`, language kept |
| First start | Copy of the credentials | pass / fail / not applicable | Not applicable because there is no `secrets.json` (or the values from checking the copy) |
| Update channels | SERGULATH CLI (beta / stable) | pass / fail | `beta=<version> (newer=true)`, `stable=<version> (newer=false)` |
| Screen check | `cua-driver` check of the main features (<items>) | pass / fail | Measured results checked in the normal desktop session |
| VR headset check | <how the VR UI looks, and so on> | not done | Needs a person to wear the headset, so handed over to a maintainer |

### For the maintainers to check (items not done)

- <items a person checks while wearing the headset, and what to check>

### Remaining concerns and defects

- <defects found and points that need more investigation ("none" if there are none)>
```
