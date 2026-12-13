Unicode true
; Set the compression algorithm. Default is LZMA.
!if "{{compression}}" == ""
  SetCompressor /SOLID lzma
!else
  SetCompressor /SOLID "{{compression}}"
!endif

!include MUI2.nsh
!include FileFunc.nsh
!include x64.nsh
!include WordFunc.nsh
!include "StrFunc.nsh"
!include "Win\COM.nsh"
!include "Win\Propkey.nsh"
${StrCase}
${StrLoc}

!define MANUFACTURER "{{manufacturer}}"
!define PRODUCTNAME "{{product_name}}"
!define FILEDISCRIPTION "{{file_description}}"
!define VERSION "{{version}}"
!define VERSIONWITHBUILD "{{version_with_build}}"
!define INSTALLMODE "{{install_mode}}"
!define LICENSE "{{license}}"
!define INSTALLERICON "{{installer_icon}}"
!define SIDEBARIMAGE "{{sidebar_image}}"
!define HEADERIMAGE "{{header_image}}"
!define MAINBINARYNAME "{{main_binary_name}}"
!define MAINBINARYSRCPATH "{{main_binary_path}}"
; The Python sidecar that packages up to 0.4 carried beside the app. 0.5.0 has none; the
; installer still stops and removes the one an older install left behind.
!define SIDECARBINARYNAME "vrct-vox-sidecar"
!define BUNDLEID "{{bundle_id}}"
; The app ID up to 0.6.x (ADR-014, 2.6). Its data folders are removed with the app's own when
; the user asks to delete the app data (2.5); native/app-identity's tests keep it in step.
!define OLDBUNDLEID "io.github.kein5.vrct-vox"
!define COPYRIGHT "{{copyright}}"
!define OUTFILE "{{out_file}}"
!define ARCH "{{arch}}"
!define PLUGINSPATH "{{additional_plugins_path}}"
!define ALLOWDOWNGRADES "{{allow_downgrades}}"
!define DISPLAYLANGUAGESELECTOR "{{display_language_selector}}"
!define INSTALLWEBVIEW2MODE "{{install_webview2_mode}}"
!define WEBVIEW2INSTALLERARGS "{{webview2_installer_args}}"
!define WEBVIEW2BOOTSTRAPPERPATH "{{webview2_bootstrapper_path}}"
!define WEBVIEW2INSTALLERPATH "{{webview2_installer_path}}"
; Registry identity: upgrades find the stored install location by this key, and the Apps list
; entry has the same name (ADR-014, 2.5). Up to 0.6.x both were VRCT-VOX (OLDINSTALLREGNAME).
; An update reads the new key first and then the old one, writes the new keys, and only then
; removes the old ones (RemoveOldKeys), so the Apps list keeps one entry.
; Settings and models live in the install folder on Windows. The only folder an update moves is
; the default one up to 0.5.0, $LOCALAPPDATA\${OLDINSTALLFOLDER}, to $LOCALAPPDATA\${PRODUCTNAME}
; (MoveInstallFolder); a folder the user chose stays. native/app-identity's tests keep these
; names in step with WINDOWS_INSTALL and INSTALLER_MOVED_FROM there.
!define INSTALLREGNAME "ASTAROT"
!define OLDINSTALLREGNAME "VRCT-VOX"
!define OLDINSTALLFOLDER "VRCT-VOX"
; Left in the moved folder for the app, which rewrites the paths saved under the old folder at
; its next start and removes it (astarot_core::storage::installer).
!define MOVEDFROMFILE "installer_moved_from.txt"
; Shortcuts carry the display name. Up to 0.5.0 they carried the binary's name of then
; (vrct-vox); an update replaces those (MigrateOldShortcuts) and the uninstaller removes both.
!define SHORTCUTNAME "${PRODUCTNAME}"
!define OLDSHORTCUTNAME "vrct-vox"
!define OLDSTARTMENUFOLDER "VRCT-VOX"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${INSTALLREGNAME}"
!define MANUPRODUCTKEY "Software\${MANUFACTURER}\${INSTALLREGNAME}"
!define OLDUNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${OLDINSTALLREGNAME}"
!define OLDMANUPRODUCTKEY "Software\${MANUFACTURER}\${OLDINSTALLREGNAME}"
; The main binary's name up to 0.6.x (ADR-014, 2.5, 3 and 8; ${MAINBINARYNAME} from 0.7.0).
; An install may still run it while it is updated, and a package of another version (/VERSION)
; may carry it in place of ${MAINBINARYNAME}.exe. The package's own name is the one installed
; ($main_binary), and the binary under the other name is removed once the shortcuts lead to it.
; native/app-identity's tests keep it in step with EXECUTABLE there.
!define OTHERBINARYNAME "vrct-vox"
; The SteamVR application manifest a package ships beside the binary from 0.7.0 (#1384). SteamVR
; lists the install among its applications by it and may start the binary with itself. The binary
; takes the install out of SteamVR's list when it is started with --steamvr-unregister (Section
; Uninstall). native/app-identity's steamvr::MANIFEST is the same name; src-tauri's tests keep
; them in step.
!define STEAMVRMANIFEST "astarot.vrmanifest"
!define UNINSTALLERSIGNCOMMAND "{{uninstaller_sign_cmd}}"
!define ESTIMATEDSIZE "{{estimated_size}}"
; One run of this installer at a time in the user's session (.onInit): the in-app update and a
; setup started by hand would otherwise work in the same $INSTDIR\.upd, which each run empties
; when it starts. The name is fixed rather than made from INSTALLREGNAME, so installers keep
; excluding each other when the registry names change.
!define INSTALLERMUTEX "Local\ASTAROT-setup"

; tools/nsis_installer.py fills in this template with the values the Tauri bundler gives it (the
; packages carry the CPUI app from 0.9.0, which is not a Tauri app) and writes the script where
; Tauri wrote it: target\<profile>\nsis\x64\ in the Cargo workspace's target folder at the
; repository's root (#1353). The files beside it are four folders up, under src-tauri\.
;
; The SHA-256 of the package this installer was released with, written into
; nsis\package-hashes.nsh by tools/installer_package_hashes.py once the ZIP exists
; (release.yml). It makes the installer refuse a package that was replaced on the release
; page, even together with its .sha256 file. A release build sets ASTAROT_REQUIRE_PACKAGE_HASHES=1
; so a missing file stops the build; other builds fall back to the published .sha256 file.
!if "$%ASTAROT_REQUIRE_PACKAGE_HASHES%" == "1"
  !include "..\..\..\..\distribution\nsis\package-hashes.nsh"
  !ifndef PACKAGE_SHA256
    !error "nsis\package-hashes.nsh must define PACKAGE_SHA256"
  !endif
!else
  !include /NONFATAL "..\..\..\..\distribution\nsis\package-hashes.nsh"
!endif
!ifdef PACKAGE_SHA256
  !echo "VRCT-VOX package checksum built in: ${PACKAGE_SHA256}"
!else
  !echo "VRCT-VOX package checksum not built in; the installer checks the published .sha256 file"
!endif

Name "${PRODUCTNAME}"
BrandingText "${COPYRIGHT}"
OutFile "${OUTFILE}"

VIProductVersion "${VERSIONWITHBUILD}"
VIAddVersionKey "ProductName" "${PRODUCTNAME}"
VIAddVersionKey "FileDescription" "${PRODUCTNAME}"
VIAddVersionKey "LegalCopyright" "${COPYRIGHT}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"

; Plugins path, currently exists for linux only
!if "${PLUGINSPATH}" != ""
    !addplugindir "${PLUGINSPATH}"
!endif

!if "${UNINSTALLERSIGNCOMMAND}" != ""
  !uninstfinalize '${UNINSTALLERSIGNCOMMAND}'
!endif

; Handle install mode, `perUser`, `perMachine` or `both`
!if "${INSTALLMODE}" == "perMachine"
  RequestExecutionLevel highest
!endif

!if "${INSTALLMODE}" == "currentUser"
  RequestExecutionLevel user
!endif

!if "${INSTALLMODE}" == "both"
  !define MULTIUSER_MUI
  !define MULTIUSER_INSTALLMODE_INSTDIR "${PRODUCTNAME}"
  !define MULTIUSER_INSTALLMODE_COMMANDLINE
  !if "${ARCH}" == "x64"
    !define MULTIUSER_USE_PROGRAMFILES64
  !else if "${ARCH}" == "arm64"
    !define MULTIUSER_USE_PROGRAMFILES64
  !endif
  !define MULTIUSER_INSTALLMODE_DEFAULT_REGISTRY_KEY "${UNINSTKEY}"
  !define MULTIUSER_INSTALLMODE_DEFAULT_REGISTRY_VALUENAME "CurrentUser"
  !define MULTIUSER_INSTALLMODEPAGE_SHOWUSERNAME
  !define MULTIUSER_INSTALLMODE_FUNCTION RestorePreviousInstallLocation
  !define MULTIUSER_EXECUTIONLEVEL Highest
  !include MultiUser.nsh
!endif

; installer icon
!if "${INSTALLERICON}" != ""
  !define MUI_ICON "${INSTALLERICON}"
!endif

; installer sidebar image
!if "${SIDEBARIMAGE}" != ""
  !define MUI_WELCOMEFINISHPAGE_BITMAP "${SIDEBARIMAGE}"
!endif

; installer header image
!if "${HEADERIMAGE}" != ""
  !define MUI_HEADERIMAGE
  !define MUI_HEADERIMAGE_BITMAP  "${HEADERIMAGE}"
!endif

; Define registry key to store installer language
!define MUI_LANGDLL_REGISTRY_ROOT "HKCU"
!define MUI_LANGDLL_REGISTRY_KEY "${MANUPRODUCTKEY}"
!define MUI_LANGDLL_REGISTRY_VALUENAME "Installer Language"

; The app's in-app updater (src-tauri/src/app_update.rs, through the Tauri
; updater) runs this installer with /P /UPDATE /R /ARGS ...
; An update keeps what the user chose at installation: the UI language
; setting and the shortcuts. Set in .onInit.
; There is one app package. Apps up to 0.5 pass /EDITION=cpu|gpu when they
; update themselves; the installer accepts the option and ignores it (#288).
Var UpdateMode

; ADR-014, 2.5: where the install is ($PrevInstallLocation), read from the key this version
; writes or else from the one up to 0.6.x, and the Apps list entry that goes with it
; ($PrevUninstKey). An install in the default folder up to 0.5.0 ($MoveFrom) moves to the
; default folder of today ($MoveTo): RestorePreviousInstallLocation, MoveInstallFolder.
Var PrevInstallLocation
Var PrevUninstKey
Var MoveFrom
Var MoveTo
; ADR-014, 2.5, 3 and 8: the main binary, without .exe, of the package this run installs
; (${MAINBINARYNAME}, or ${OTHERBINARYNAME} in a package of another version), and the other name,
; which the update removes. The shortcuts, the Apps list and /R start $main_binary.
Var main_binary
Var stale_binary
; "1" when the install had the main binary under $stale_binary before this update.
Var binary_renamed
; The running main binary the user is asked to close (CheckIfAppIsRunning).
Var running_binary
; What NormalizeFolderPath reads and writes.
Var folder_path

!macro FOLDER_FUNCTIONS un
; $folder_path in the form two folders are compared in: the full path with \ between names, the
; long form of each name when the folder exists (an 8.3 name typed on the directory page), and
; no \ at the end but for a drive's root. StrCmp then compares without case, as Windows does.
Function ${un}NormalizeFolderPath
  Push $0
  Push $1
  Push $2
  StrCpy $0 $folder_path
  ${If} $0 != ""
    System::Call 'kernel32::GetFullPathName(t r0, i ${NSIS_MAX_STRLEN}, t .r1, p 0) i .r2'
    ${If} $2 > 0
    ${AndIf} $2 < ${NSIS_MAX_STRLEN}
      StrCpy $0 $1
    ${EndIf}
    System::Call 'kernel32::GetLongPathName(t r0, t .r1, i ${NSIS_MAX_STRLEN}) i .r2'
    ${If} $2 > 0
    ${AndIf} $2 < ${NSIS_MAX_STRLEN}
      StrCpy $0 $1
    ${EndIf}
    StrLen $1 $0
    StrCpy $2 $0 1 -1
    ${If} $1 > 3
    ${AndIf} $2 == "\"
      StrCpy $0 $0 -1
    ${EndIf}
  ${EndIf}
  StrCpy $folder_path $0
  ClearErrors
  Pop $2
  Pop $1
  Pop $0
FunctionEnd
!macroend
!insertmacro FOLDER_FUNCTIONS ""
!insertmacro FOLDER_FUNCTIONS "un."

; Sets ${same_result} to "1" when ${same_first} and ${same_second} name the same folder
; (NormalizeFolderPath), else to "0". ${un} is "" in the installer and "un." in the uninstaller.
!macro SameFolder un same_first same_second same_result
  StrCpy $folder_path "${same_first}"
  Call ${un}NormalizeFolderPath
  Push $folder_path
  StrCpy $folder_path "${same_second}"
  Call ${un}NormalizeFolderPath
  Exch $folder_path
  Pop ${same_result}
  ${If} ${same_result} == $folder_path
    StrCpy ${same_result} "1"
  ${Else}
    StrCpy ${same_result} "0"
  ${EndIf}
!macroend

!macro OLD_KEYS_FUNCTION un
; ADR-014, 2.5, 6: removes the keys an installer up to 0.6.x wrote (the install location and the
; Apps list entry) once the keys of this version record the install, so that the Apps list shows
; one entry. Keys that record another install, in another folder that still has its
; uninstaller, stay with it.
Function ${un}RemoveOldKeys
  Push $0
  Push $1
  ReadRegStr $0 SHCTX "${OLDMANUPRODUCTKEY}" ""
  ${If} $0 == ""
    ReadRegStr $0 SHCTX "${OLDUNINSTKEY}" "InstallLocation"
    StrCpy $1 $0 1
    ${IfThen} $1 == '"' ${|} StrCpy $0 $0 -1 1 ${|}
  ${EndIf}
  ${If} $0 != ""
    !insertmacro SameFolder "${un}" "$0" "$INSTDIR" $1
    ${If} $1 != "1"
    ${AndIf} ${FileExists} "$0\uninstall.exe"
      DetailPrint "Kept the registry keys of another install"
      Goto old_keys_done
    ${EndIf}
  ${EndIf}
  DeleteRegKey SHCTX "${OLDUNINSTKEY}"
  DeleteRegKey SHCTX "${OLDMANUPRODUCTKEY}"
  old_keys_done:
  ClearErrors
  Pop $1
  Pop $0
FunctionEnd
!macroend
!insertmacro OLD_KEYS_FUNCTION ""
!insertmacro OLD_KEYS_FUNCTION "un."

; Installer pages, must be ordered as they appear
; 1. Welcome Page
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!insertmacro MUI_PAGE_WELCOME

; 2. License Page (if defined)
!if "${LICENSE}" != ""
  !define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
  !insertmacro MUI_PAGE_LICENSE "${LICENSE}"
!endif

; 3. Install mode (if it is set to `both`)
!if "${INSTALLMODE}" == "both"
  !define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
  !insertmacro MULTIUSER_PAGE_INSTALLMODE
!endif

; 4-1. Choose language page
Var DropListLanguages
Var SelectedLangage
Var DialogChooseLanguage
; The UI language the app asked for (/UILANG=, set in .onInit). Declared above the page that reads
; it: makensis reads a variable named above its Var line as plain text, and the page then always
; preselected English, /UILANG=ja too (#1261).
Var UILang
; The UI language the settings in $INSTDIR are set to: "ja", "en", or "" (ReadSavedUiLanguage).
Var SavedUiLanguage

; Sets $SavedUiLanguage from $INSTDIR\config.json: the language of the install this run goes over
; (#1261). The file is not parsed as JSON (see the note where installer_language.txt is written):
; the app writes one key a line, `    "UI_LANGUAGE": "ja",`, so the key's line is found as text and
; its value read from it. Only ASCII is compared, so the code page FileRead reads in does not
; matter. "" without the file or without the key, or for a language the app no longer has.
Function ReadSavedUiLanguage
  Push $0
  Push $1
  Push $2
  StrCpy $SavedUiLanguage ""
  ClearErrors
  FileOpen $0 "$INSTDIR\config.json" r
  ${IfNot} ${Errors}
    saved_language_line:
      ClearErrors
      FileRead $0 $1
      IfErrors saved_language_done
      ${StrLoc} $2 $1 '"UI_LANGUAGE"' ">"
      StrCmp $2 "" saved_language_line
      ${StrLoc} $2 $1 '"ja"' ">"
      ${If} $2 != ""
        StrCpy $SavedUiLanguage "ja"
      ${Else}
        ${StrLoc} $2 $1 '"en"' ">"
        ${IfThen} $2 != "" ${|} StrCpy $SavedUiLanguage "en" ${|}
      ${EndIf}
    saved_language_done:
    FileClose $0
  ${EndIf}
  ClearErrors
  Pop $2
  Pop $1
  Pop $0
FunctionEnd

Page custom PageChooseLanguage PageLeaveChooseLanguage
Function PageChooseLanguage
    ; An update leaves the app's language setting alone.
    ${IfThen} $UpdateMode == 1 ${|} Abort ${|}
    !insertmacro MUI_HEADER_TEXT "Initial Settings" "Set the language of the ${PRODUCTNAME} UI (can be changed later)."
    nsDialogs::Create 1018
    Pop $DialogChooseLanguage

    ${If} $DialogChooseLanguage == error
        Abort
    ${EndIf}

    ${NSD_CreateLabel} 0 21u 30% 12u "UI Language"
    ${NSD_CreateDropList} 33% 20u 33% 12u ""
    Pop $DropListLanguages
    ${NSD_CB_AddString} $DropListLanguages "English"
    ${NSD_CB_AddString} $DropListLanguages "日本語"

    ; Preselect based on /UILANG= (passed from the app when launched from
    ; within VRCT). Run by hand, there is none: the language the settings this
    ; run installs over are in, so that clicking through keeps it (#1261).
    ; Falls back to English on first-time installs, and for Korean and
    ; Chinese, which were UI languages until 0.1.0.
    ${If} $UILang == ""
        Call ReadSavedUiLanguage
        StrCpy $UILang $SavedUiLanguage
    ${EndIf}
    ${If} $UILang == "ja"
        ${NSD_CB_SelectString} $DropListLanguages "日本語"
        StrCpy $SelectedLangage "ja"
    ${Else}
        ${NSD_CB_SelectString} $DropListLanguages "English"
        StrCpy $SelectedLangage "en"
    ${EndIf}
    nsDialogs::Show
FunctionEnd

Function PageLeaveChooseLanguage
    ; When the user picks a language here, apply it to the rest of the
    ; installer chrome too (Back/Next/Cancel etc.) by switching $LANGUAGE.
    ; Pages already rendered before this one stay in their prior language;
    ; subsequent MUI pages pick up the new $LANGUAGE at render time.
    ${NSD_GetText} $DropListLanguages $0
    ${If} "English" == $0
        StrCpy $SelectedLangage "en"
        StrCpy $LANGUAGE ${LANG_ENGLISH}
    ${ElseIf} "日本語" == $0
        StrCpy $SelectedLangage "ja"
        StrCpy $LANGUAGE ${LANG_JAPANESE}
    ${EndIf}
FunctionEnd

; Release channel (stable/beta) and specific-version pinning are controlled
; only via the /CHANNEL= and /VERSION= CLI flags (set by VRCT's own Updater
; tab -- see .onInit below and Section Install). Deliberately no GUI page
; for these: a user who double-clicks setup.exe standalone just gets the
; latest release of the channel this installer itself was published for,
; with no extra decisions to make.

; No components page: EarlyChecks, WebView2 and Install are all required.
; The page only let a user untick the WebView2 runtime or the app itself.

; 4-4. Custom page to ask user if he wants to reinstall/uninstall
;    only if a previous installtion was detected
; The version /VERSION= names (.onInit), "" without it. Declared above the page that reads it:
; makensis reads a variable named above its Var line as plain text.
Var TargetVersion
Var ReinstallPageCheck
Page custom PageReinstall PageLeaveReinstall
Function PageReinstall
  ; Uninstall previous WiX installation if exists.
  ;
  ; A WiX installer stores the isntallation info in registry
  ; using a UUID and so we have to loop through all keys under
  ; `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall`
  ; and check if `DisplayName` and `Publisher` keys match ${PRODUCTNAME} and ${MANUFACTURER}
  ;
  ; This has a potentional issue that there maybe another installation that matches
  ; our ${PRODUCTNAME} and ${MANUFACTURER} but wasn't installed by our WiX installer,
  ; however, this should be fine since the user will have to confirm the uninstallation
  ; and they can chose to abort it if doesn't make sense.
  StrCpy $0 0
  wix_loop:
    EnumRegKey $1 HKLM "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall" $0
    StrCmp $1 "" wix_done ; Exit loop if there is no more keys to loop on
    IntOp $0 $0 + 1
    ReadRegStr $R0 HKLM "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\$1" "DisplayName"
    ReadRegStr $R1 HKLM "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\$1" "Publisher"
    StrCmp "$R0$R1" "${PRODUCTNAME}${MANUFACTURER}" 0 wix_loop
    ReadRegStr $R0 HKLM "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\$1" "UninstallString"
    ${StrCase} $R1 $R0 "L"
    ${StrLoc} $R0 $R1 "msiexec" ">"
    StrCmp $R0 0 0 wix_done
    StrCpy $R7 "wix"
    StrCpy $R6 "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\$1"
    Goto compare_version
  wix_done:

  ; Check if there is an existing installation, if not, abort the reinstall page. Its entry may
  ; still have the name up to 0.6.x (ReadPreviousInstall).
  ReadRegStr $R0 SHCTX "$PrevUninstKey" ""
  ReadRegStr $R1 SHCTX "$PrevUninstKey" "UninstallString"
  ${IfThen} "$R0$R1" == "" ${|} Abort ${|}

  ; Compare this installar version with the existing installation
  ; and modify the messages presented to the user accordingly
  compare_version:
  StrCpy $R4 "$(older)"
  ${If} $R7 == "wix"
    ReadRegStr $R0 HKLM "$R6" "DisplayVersion"
  ${Else}
    ReadRegStr $R0 SHCTX "$PrevUninstKey" "DisplayVersion"
  ${EndIf}
  ${IfThen} $R0 == "" ${|} StrCpy $R4 "$(unknown)" ${|}

  ; Compare the version this run installs: the one /VERSION names, else this installer's own
  ; (the same choice as $effective_version in Section Install).
  ${If} $TargetVersion != ""
    nsis_tauri_utils::SemverCompare $TargetVersion $R0
  ${Else}
    nsis_tauri_utils::SemverCompare "${VERSION}" $R0
  ${EndIf}
  Pop $R0
  ; Reinstalling the same version
  ${If} $R0 == 0
    StrCpy $R1 "$(alreadyInstalledLong)"
    StrCpy $R2 "$(addOrReinstall)"
    StrCpy $R3 "$(uninstallApp)"
    !insertmacro MUI_HEADER_TEXT "$(alreadyInstalled)" "$(chooseMaintenanceOption)"
    StrCpy $R5 "2"
  ; Upgrading
  ${ElseIf} $R0 == 1
    StrCpy $R1 "$(olderOrUnknownVersionInstalled)"
    StrCpy $R2 "$(uninstallBeforeInstalling)"
    StrCpy $R3 "$(dontUninstall)"
    !insertmacro MUI_HEADER_TEXT "$(alreadyInstalled)" "$(chooseHowToInstall)"
    StrCpy $R5 "1"
  ; Downgrading
  ${ElseIf} $R0 == -1
    StrCpy $R1 "$(newerVersionInstalled)"
    StrCpy $R2 "$(uninstallBeforeInstalling)"
    !if "${ALLOWDOWNGRADES}" == "true"
      StrCpy $R3 "$(dontUninstall)"
    !else
      StrCpy $R3 "$(dontUninstallDowngrade)"
    !endif
    !insertmacro MUI_HEADER_TEXT "$(alreadyInstalled)" "$(chooseHowToInstall)"
    StrCpy $R5 "1"
  ${Else}
    Abort
  ${EndIf}

  Call SkipIfPassive

  nsDialogs::Create 1018
  Pop $R4
  ${IfThen} $(^RTL) == 1 ${|} nsDialogs::SetRTL $(^RTL) ${|}

  ${NSD_CreateLabel} 0 0 100% 24u $R1
  Pop $R1

  ${NSD_CreateRadioButton} 30u 50u -30u 8u $R2
  Pop $R2
  ${NSD_OnClick} $R2 PageReinstallUpdateSelection

  ${NSD_CreateRadioButton} 30u 70u -30u 8u $R3
  Pop $R3
  ; disable this radio button if downgrading and downgrades are disabled
  !if "${ALLOWDOWNGRADES}" == "false"
    ${IfThen} $R0 == -1 ${|} EnableWindow $R3 0 ${|}
  !endif
  ${NSD_OnClick} $R3 PageReinstallUpdateSelection

  ; Check the first radio button if this the first time
  ; we enter this page or if the second button wasn't
  ; selected the last time we were on this page
  ${If} $ReinstallPageCheck != 2
    SendMessage $R2 ${BM_SETCHECK} ${BST_CHECKED} 0
  ${Else}
    SendMessage $R3 ${BM_SETCHECK} ${BST_CHECKED} 0
  ${EndIf}

  ${NSD_SetFocus} $R2
  nsDialogs::Show
FunctionEnd
Function PageReinstallUpdateSelection
  ${NSD_GetState} $R2 $R1
  ${If} $R1 == ${BST_CHECKED}
    StrCpy $ReinstallPageCheck 1
  ${Else}
    StrCpy $ReinstallPageCheck 2
  ${EndIf}
FunctionEnd
Var deferred_kind
Var deferred_uninstall
Var deferred_location
Function PageLeaveReinstall
  ; Back may change the choice, so never carry a previous decision forward.
  StrCpy $deferred_kind ""
  StrCpy $deferred_uninstall ""
  StrCpy $deferred_location ""
  ${NSD_GetState} $R2 $R1

  ; $R5 holds whether we are reinstalling the same version or not
  ; $R5 == "1" -> different versions
  ; $R5 == "2" -> same version
  ;
  ; $R1 holds the radio buttons state. its meaning is dependant on the context
  ${If} $R5 == "1"
    ${If} $R1 == "1"
      ${If} $R7 == "wix"
        StrCpy $deferred_kind "wix"
        ReadRegStr $deferred_uninstall HKLM "$R6" "UninstallString"
        ReadRegStr $deferred_location HKLM "$R6" "InstallLocation"
      ${Else}
        StrCpy $deferred_kind "nsis"
        ReadRegStr $deferred_uninstall SHCTX "$PrevUninstKey" "UninstallString"
        StrCpy $deferred_location $PrevInstallLocation
      ${EndIf}
    ${EndIf}
    Return
  ${EndIf}
  StrCmp $R1 "1" reinst_done ; Same version? skip uninstalling

    HideWindow
    ClearErrors

    ; $4: the folder the uninstaller runs in. The install there may be in the default folder up
    ; to 0.5.0 while $INSTDIR is the one it moves to (RestorePreviousInstallLocation).
    StrCpy $4 $INSTDIR
    ${If} $R7 == "wix"
      ReadRegStr $R1 HKLM "$R6" "UninstallString"
      ExecWait '$R1' $0
    ${Else}
      ${IfThen} $PrevInstallLocation != "" ${|} StrCpy $4 $PrevInstallLocation ${|}
      ReadRegStr $R1 SHCTX "$PrevUninstKey" "UninstallString"
      ExecWait '$R1 /P _?=$4' $0
    ${EndIf}

    BringToFront

    ${IfThen} ${Errors} ${|} StrCpy $0 2 ${|} ; ExecWait failed, set fake exit code

    ${If} $0 <> 0
    ${OrIf} ${FileExists} "$4\${MAINBINARYNAME}.exe"
    ${OrIf} ${FileExists} "$4\${OTHERBINARYNAME}.exe"
      ${If} $0 = 1 ; User aborted uninstaller?
        StrCmp $R5 "2" 0 +2 ; Is the existing install the same version?
          Quit ; ...yes, already installed, we are done
        Abort
      ${EndIf}
      MessageBox MB_ICONEXCLAMATION "$(unableToUninstall)"
      Abort
    ${Else}
      StrCpy $0 $R1 1
      ${IfThen} $0 == '"' ${|} StrCpy $R1 $R1 -1 1 ${|} ; Strip quotes from UninstallString
      Delete $R1
      RMDir $4
    ${EndIf}
  reinst_done:
FunctionEnd

; 5. Choose install directoy page
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!insertmacro MUI_PAGE_DIRECTORY

; 6. Start menu shortcut page
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
Var AppStartMenuFolder
!insertmacro MUI_PAGE_STARTMENU Application $AppStartMenuFolder

; 7. Installation page
!insertmacro MUI_PAGE_INSTFILES



; 8. Finish page
;
; Don't auto jump to finish page after installation page,
; because the installation page has useful info that can be used debug any issues with the installer.
!define MUI_FINISHPAGE_NOAUTOCLOSE
; Use show readme button in the finish page as a button create a desktop shortcut
!define MUI_FINISHPAGE_SHOWREADME
!define MUI_FINISHPAGE_SHOWREADME_TEXT "$(createDesktop)"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION CreateDesktopShortcut
; Show run app after installation.
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_FUNCTION RunMainBinary
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!insertmacro MUI_PAGE_FINISH

Function RunMainBinary
  nsis_tauri_utils::RunAsUser "$INSTDIR\$main_binary.exe" ""
FunctionEnd

; Uninstaller Pages
; 1. Confirm uninstall page
Var DeleteAppDataCheckbox
Var DeleteAppDataCheckboxState
!define /ifndef WS_EX_LAYOUTRTL         0x00400000
!define MUI_PAGE_CUSTOMFUNCTION_SHOW un.ConfirmShow
Function un.ConfirmShow
    FindWindow $1 "#32770" "" $HWNDPARENT ; Find inner dialog
    ${If} $(^RTL) == 1
      System::Call 'USER32::CreateWindowEx(i${__NSD_CheckBox_EXSTYLE}|${WS_EX_LAYOUTRTL},t"${__NSD_CheckBox_CLASS}",t "$(deleteAppData)",i${__NSD_CheckBox_STYLE},i 50,i 100,i 400, i 25,i$1,i0,i0,i0)i.s'
    ${Else}
      System::Call 'USER32::CreateWindowEx(i${__NSD_CheckBox_EXSTYLE},t"${__NSD_CheckBox_CLASS}",t "$(deleteAppData)",i${__NSD_CheckBox_STYLE},i 0,i 100,i 400, i 25,i$1,i0,i0,i0)i.s'
    ${EndIf}
    Pop $DeleteAppDataCheckbox
    SendMessage $HWNDPARENT ${WM_GETFONT} 0 0 $1
    SendMessage $DeleteAppDataCheckbox ${WM_SETFONT} $1 1
FunctionEnd
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE un.ConfirmLeave
Function un.ConfirmLeave
    SendMessage $DeleteAppDataCheckbox ${BM_GETCHECK} 0 0 $DeleteAppDataCheckboxState
FunctionEnd
!insertmacro MUI_UNPAGE_CONFIRM

; 2. Uninstalling Page
!insertmacro MUI_UNPAGE_INSTFILES

;Languages
{{#each languages}}
!insertmacro MUI_LANGUAGE "{{this}}"
{{/each}}
!insertmacro MUI_RESERVEFILE_LANGDLL
{{#each language_files}}
  !include "{{this}}"
{{/each}}
; Messages of this template, in the installer's languages (tauri.conf.json).
!ifdef LANG_ENGLISH
  LangString anotherRunIsActive ${LANG_ENGLISH} "Another ${PRODUCTNAME} installation or update is already running. Wait until it finishes, then run this installer again."
!endif
!ifdef LANG_JAPANESE
  LangString anotherRunIsActive ${LANG_JAPANESE} "${PRODUCTNAME}のインストールか更新がすでに動いています。それが終わってから、もう一度このインストーラーを実行してください。"
!endif
!if "${INSTALLWEBVIEW2MODE}" == "skip"
  !ifdef LANG_ENGLISH
    LangString targetNeedsWebview2 ${LANG_ENGLISH} "${PRODUCTNAME} $TargetVersion needs the Microsoft Edge WebView2 Runtime, which this installer cannot install. Nothing was changed.$\n$\nInstall the WebView2 Runtime from https://developer.microsoft.com/microsoft-edge/webview2/ and run this installer again."
  !endif
  !ifdef LANG_JAPANESE
    LangString targetNeedsWebview2 ${LANG_JAPANESE} "${PRODUCTNAME} $TargetVersionにはMicrosoft Edge WebView2ランタイムが要りますが、このインストーラーでは入れられません。何も変えていません。$\n$\nhttps://developer.microsoft.com/microsoft-edge/webview2/ からWebView2ランタイムを入れてから、このインストーラーをもう一度実行してください。"
  !endif
!endif

!macro SetContext
  !if "${INSTALLMODE}" == "currentUser"
    SetShellVarContext current
  !else if "${INSTALLMODE}" == "perMachine"
    SetShellVarContext all
  !endif

  ${If} ${RunningX64}
    !if "${ARCH}" == "x64"
      SetRegView 64
    !else if "${ARCH}" == "arm64"
      SetRegView 64
    !else
      SetRegView 32
    !endif
  ${EndIf}
!macroend

Var PassiveMode
Var SelectedChannel
; The handle of INSTALLERMUTEX. It stays open until this run ends, when Windows closes it; a run
; that stops unexpectedly leaves nothing behind that blocks the next one.
Var InstallerMutex
; This run's own folder for what it downloads (the package, its checksum, WebView2): inside
; $PLUGINSDIR, a new folder under $TEMP that NSIS makes for each run (or stops the run when it
; cannot) and removes when the run ends. Nothing else uses the folder, so no other program and
; no installer of another version reads or deletes these files. A download continues (/RESUME)
; only between the attempts of this run.
Var download_dir
Function .onInit
  ; Before anything that changes files or settings: the registry value below, the pages, the
  ; download, $INSTDIR\.upd. ERROR_ACCESS_DENIED means a run with other rights holds the name.
  ; Any other failure gives no handle and no guard, as with installers before this check.
  System::Call 'kernel32::CreateMutexW(p 0, i 0, w "${INSTALLERMUTEX}") p .r1 ?e'
  Pop $0
  StrCpy $InstallerMutex $1
  ${If} $0 = 183 ; ERROR_ALREADY_EXISTS
  ${OrIf} $0 = 5 ; ERROR_ACCESS_DENIED
    Call AnotherRunIsActive
  ${EndIf}

  ; Embed notices in setup.exe even when the application download fails.
  InitPluginsDir
  StrCpy $download_dir "$PLUGINSDIR\package"
  Push $OUTDIR
  SetOutPath "$PLUGINSDIR\licenses\nscurl"
  File "..\..\..\..\distribution\nsis\licenses\nscurl\LICENSE*.md"
  Pop $0
  SetOutPath "$0"
  ClearErrors

  ${GetOptions} $CMDLINE "/P" $PassiveMode
  IfErrors +2 0
    StrCpy $PassiveMode 1

  ${GetOptions} $CMDLINE "/UPDATE" $UpdateMode
  IfErrors +2 0
    StrCpy $UpdateMode 1

  ; /EDITION= (cpu or gpu, from apps up to 0.5) is not read: every edition
  ; installs the same package, ASTAROT.zip (VRCT-VOX.zip up to 0.6.x).

  ; Pin the downloaded app package to a specific released version instead of
  ; always fetching the latest from the HF "main" revision (e.g.
  ; "/VERSION=3.4.2" for rollback). Falls back to latest when omitted.
  ${GetOptions} $CMDLINE "/VERSION=" $0
  IfErrors +2 0
    StrCpy $TargetVersion $0
  !if "${INSTALLWEBVIEW2MODE}" == "skip"
    ; Before the pages, the registry and an uninstall of the same version can change anything.
    ${IfThen} $TargetVersion != "" ${|} Call StopIfTargetNeedsWebView2 ${|}
  !endif

  ; Default the release channel page to whatever channel this very
  ; installer was itself built/published for (a setup.exe downloaded from
  ; the beta GitHub release has "-beta"/"-rc" baked into ${VERSION}), so a
  ; standalone run without any flags still lands on a sensible default.
  ${StrLoc} $0 "${VERSION}" "-beta" ">"
  ${If} $0 == ""
    ${StrLoc} $0 "${VERSION}" "-rc" ">"
  ${EndIf}
  ${If} $0 == ""
    StrCpy $SelectedChannel "stable"
  ${Else}
    StrCpy $SelectedChannel "beta"
  ${EndIf}

  ; Launched from within the app (e.g. the user is on the beta channel and
  ; clicks "reinstall"): use VRCT's current channel setting
  ; instead of the baked-in default above.
  ${GetOptions} $CMDLINE "/CHANNEL=" $0
  IfErrors +2 0
    StrCpy $SelectedChannel $0

  ; Preselect the UI language when launched from within the app (e.g.
  ; "/UILANG=ja" from the in-app updater). Both the installer chrome
  ; (via MUI_LANGDLL_REGISTRY_VALUENAME) and the initial value of the
  ; custom PageChooseLanguage default to it. The page is still shown so
  ; the user can change their mind before installing.
  ; Before that, the language an installer up to 0.6.x kept under its own key (ADR-014, 2.5, 1)
  ; moves to the key the chrome reads, unless that key has one.
  ReadRegStr $0 HKCU "${MANUPRODUCTKEY}" "Installer Language"
  ${If} $0 == ""
    ReadRegStr $0 HKCU "${OLDMANUPRODUCTKEY}" "Installer Language"
    ${IfThen} $0 != "" ${|} WriteRegStr HKCU "${MANUPRODUCTKEY}" "Installer Language" $0 ${|}
  ${EndIf}
  ${GetOptions} $CMDLINE "/UILANG=" $UILang
  ClearErrors
  ${If} $UILang == "en"
    WriteRegStr HKCU "${MANUPRODUCTKEY}" "Installer Language" "1033"
  ${ElseIf} $UILang == "ja"
    WriteRegStr HKCU "${MANUPRODUCTKEY}" "Installer Language" "1041"
  ${ElseIf} $UILang == "ko"
    WriteRegStr HKCU "${MANUPRODUCTKEY}" "Installer Language" "1042"
  ${ElseIf} $UILang == "zh-Hant"
    WriteRegStr HKCU "${MANUPRODUCTKEY}" "Installer Language" "1028"
  ${ElseIf} $UILang == "zh-Hans"
    WriteRegStr HKCU "${MANUPRODUCTKEY}" "Installer Language" "2052"
  ${EndIf}

  !if "${DISPLAYLANGUAGESELECTOR}" == "true"
    ; A passive update has no one to ask; the chrome keeps the stored language.
    ${If} $PassiveMode != 1
      !insertmacro MUI_LANGDLL_DISPLAY
    ${EndIf}
  !endif

  !insertmacro SetContext

  ; Where the install is, under the keys of this version or of one up to 0.6.x. Read with /D=
  ; too: the reinstall page and the old keys' removal need it.
  Call ReadPreviousInstall

  ${If} $INSTDIR == ""
    ; Set default install location
    !if "${INSTALLMODE}" == "perMachine"
      ${If} ${RunningX64}
        !if "${ARCH}" == "x64"
          StrCpy $INSTDIR "$PROGRAMFILES64\${PRODUCTNAME}"
        !else if "${ARCH}" == "arm64"
          StrCpy $INSTDIR "$PROGRAMFILES64\${PRODUCTNAME}"
        !else
          StrCpy $INSTDIR "$PROGRAMFILES\${PRODUCTNAME}"
        !endif
      ${Else}
        StrCpy $INSTDIR "$PROGRAMFILES\${PRODUCTNAME}"
      ${EndIf}
    !else if "${INSTALLMODE}" == "currentUser"
      StrCpy $INSTDIR "$LOCALAPPDATA\${PRODUCTNAME}"
    !endif

    Call RestorePreviousInstallLocation
  ${EndIf}


  !if "${INSTALLMODE}" == "both"
    !insertmacro MULTIUSER_INIT
  !endif
FunctionEnd

; Another run holds INSTALLERMUTEX (an in-app update, or a setup started by hand). Say so and end
; with exit code 2 before this run changes anything. A silent run writes the message to the
; console it was started from; any other run, passive ones included, shows it.
Function AnotherRunIsActive
  IfSilent 0 another_run_message
    System::Call 'kernel32::AttachConsole(i -1)i.r0'
    ${If} $0 != 0
      System::Call 'kernel32::GetStdHandle(i -11)i.r0'
      FileWrite $0 "$(anotherRunIsActive)$\n"
    ${EndIf}
    Goto another_run_quit
  another_run_message:
    MessageBox MB_OK|MB_ICONEXCLAMATION "$(anotherRunIsActive)" /SD IDOK
  another_run_quit:
  SetErrorLevel 2
  Quit
FunctionEnd

; The WebView2 Runtime's version: $4 from HKLM, $5 from HKCU. Microsoft's detection reads a "pv"
; that is empty or "0.0.0.0" as no Runtime, so both come back empty then.
; Edge Update keeps the machine-wide one in the 32-bit view of HKLM (under WOW6432Node on 64-bit
; Windows). Read it through that view, not the WOW6432Node path, whatever view the caller has:
; .onInit reads it before SetContext picks the 64-bit view, the WebView2 section after.
Function ReadWebView2Versions
  SetRegView 32
  ReadRegStr $4 HKLM "SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  SetRegView lastused
  ReadRegStr $5 HKCU "SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  ${IfThen} $4 == "0.0.0.0" ${|} StrCpy $4 "" ${|}
  ${IfThen} $5 == "0.0.0.0" ${|} StrCpy $5 "" ${|}
FunctionEnd

!if "${INSTALLWEBVIEW2MODE}" == "skip"
; The CPUI app (0.9.0 on) does not use WebView2, so this installer has no way to install it. A
; version before it that /VERSION names is the Tauri app, which does not start without the Runtime.
; Without one, say so and end with exit code 2, as AnotherRunIsActive does.
Function StopIfTargetNeedsWebView2
  nsis_tauri_utils::SemverCompare $TargetVersion "0.9.0-beta.1"
  Pop $0
  ${If} $0 <> -1
    Return
  ${EndIf}
  Call ReadWebView2Versions
  ${If} $4 != ""
  ${OrIf} $5 != ""
    Return
  ${EndIf}
  IfSilent 0 target_needs_webview2_message
    System::Call 'kernel32::AttachConsole(i -1)i.r0'
    ${If} $0 != 0
      System::Call 'kernel32::GetStdHandle(i -11)i.r0'
      FileWrite $0 "$(targetNeedsWebview2)$\n"
    ${EndIf}
    Goto target_needs_webview2_quit
  target_needs_webview2_message:
    MessageBox MB_OK|MB_ICONEXCLAMATION "$(targetNeedsWebview2)" /SD IDOK
  target_needs_webview2_quit:
  SetErrorLevel 2
  Quit
FunctionEnd
!endif


Section EarlyChecks
  ; Abort silent installer if downgrades is disabled
  !if "${ALLOWDOWNGRADES}" == "false"
  IfSilent 0 silent_downgrades_done
    ; If downgrading
    ${If} $R0 == -1
      System::Call 'kernel32::AttachConsole(i -1)i.r0'
      ${If} $0 != 0
        System::Call 'kernel32::GetStdHandle(i -11)i.r0'
        System::call 'kernel32::SetConsoleTextAttribute(i r0, i 0x0004)' ; set red color
        FileWrite $0 "$(silentDowngrades)"
      ${EndIf}
      Abort
    ${EndIf}
  silent_downgrades_done:
  !endif

SectionEnd

Section WebView2
  ; Check if Webview2 is already installed and skip this section
  Call ReadWebView2Versions
  StrCmp $4 "" 0 webview2_done
  StrCmp $5 "" 0 webview2_done

  ; Webview2 install modes. The bootstrapper or installer goes into this run's own folder.
  CreateDirectory "$download_dir"
  !if "${INSTALLWEBVIEW2MODE}" == "downloadBootstrapper"
    Delete "$download_dir\MicrosoftEdgeWebview2Setup.exe"
    DetailPrint "$(webview2Downloading)"
    NSISdl::download "https://go.microsoft.com/fwlink/p/?LinkId=2124703" "$download_dir\MicrosoftEdgeWebview2Setup.exe"
    Pop $0
    ${If} $0 == "success"
      DetailPrint "$(webview2DownloadSuccess)"
    ${Else}
      DetailPrint "$(webview2DownloadError)"
      Abort "$(webview2AbortError)"
    ${EndIf}
    StrCpy $6 "$download_dir\MicrosoftEdgeWebview2Setup.exe"
    Goto install_webview2
  !endif

  !if "${INSTALLWEBVIEW2MODE}" == "embedBootstrapper"
    Delete "$download_dir\MicrosoftEdgeWebview2Setup.exe"
    File "/oname=$download_dir\MicrosoftEdgeWebview2Setup.exe" "${WEBVIEW2BOOTSTRAPPERPATH}"
    DetailPrint "$(installingWebview2)"
    StrCpy $6 "$download_dir\MicrosoftEdgeWebview2Setup.exe"
    Goto install_webview2
  !endif

  !if "${INSTALLWEBVIEW2MODE}" == "offlineInstaller"
    Delete "$download_dir\MicrosoftEdgeWebView2RuntimeInstaller.exe"
    File "/oname=$download_dir\MicrosoftEdgeWebView2RuntimeInstaller.exe" "${WEBVIEW2INSTALLERPATH}"
    DetailPrint "$(installingWebview2)"
    StrCpy $6 "$download_dir\MicrosoftEdgeWebView2RuntimeInstaller.exe"
    Goto install_webview2
  !endif

  Goto webview2_done

  install_webview2:
    DetailPrint "$(installingWebview2)"
    ; $6 holds the path to the webview2 installer, quoted: $TEMP may contain spaces.
    ExecWait '"$6" ${WEBVIEW2INSTALLERARGS} /install' $1
    ; The bootstrapper/offline installer is only needed for this invocation.
    ; Remove it before handling the exit code so failure paths do not leave a
    ; stale multi-megabyte installer in %TEMP% either.
    Delete "$6"
    ${If} $1 == 0
      DetailPrint "$(webview2InstallSuccess)"
    ${Else}
      DetailPrint "$(webview2InstallError)"
      Abort "$(webview2AbortError)"
    ${EndIf}
  webview2_done:
SectionEnd

; Stops a process an install runs besides the main app. Aborts when it stays.
!macro StopLeftoverProcess name
  !if "${INSTALLMODE}" == "currentUser"
    nsis_tauri_utils::FindProcessCurrentUser "${name}"
  !else
    nsis_tauri_utils::FindProcess "${name}"
  !endif
  Pop $R0
  ${If} $R0 = 0
    !if "${INSTALLMODE}" == "currentUser"
      nsis_tauri_utils::KillProcessCurrentUser "${name}"
    !else
      nsis_tauri_utils::KillProcess "${name}"
    !endif
    Pop $R0
    Sleep 500
    ${If} $R0 <> 0
      ; It may have ended by itself between the two calls (a sidecar's watchdog).
      !if "${INSTALLMODE}" == "currentUser"
        nsis_tauri_utils::FindProcessCurrentUser "${name}"
      !else
        nsis_tauri_utils::FindProcess "${name}"
      !endif
      Pop $R0
      ${IfThen} $R0 = 0 ${|} Abort "$(failedToKillApp)" ${|}
    ${EndIf}
  ${EndIf}
!macroend

!macro FindAppProcess name
  !if "${INSTALLMODE}" == "currentUser"
    nsis_tauri_utils::FindProcessCurrentUser "${name}"
  !else
    nsis_tauri_utils::FindProcess "${name}"
  !endif
  Pop $R0
!macroend

!macro CheckIfAppIsRunning
  ; ADR-014, 2.5, 3: the app is the main binary under this version's name or under the other
  ; one (an install of 0.6.x being updated runs vrct-vox.exe). Either is what the user is asked
  ; to close.
  StrCpy $running_binary "${MAINBINARYNAME}.exe"
  !insertmacro FindAppProcess "$running_binary"
  ${If} $R0 <> 0
    StrCpy $running_binary "${OTHERBINARYNAME}.exe"
    !insertmacro FindAppProcess "$running_binary"
  ${EndIf}
  ${If} $R0 = 0
      IfSilent kill 0
      ${IfThen} $PassiveMode != 1 ${|} MessageBox MB_OKCANCEL "$(appRunningOkKill)" IDOK kill IDCANCEL cancel ${|}
      kill:
        !if "${INSTALLMODE}" == "currentUser"
          nsis_tauri_utils::KillProcessCurrentUser "$running_binary"
        !else
          nsis_tauri_utils::KillProcess "$running_binary"
        !endif
        Pop $R0
        Sleep 500
        ${If} $R0 = 0
          Goto app_check_done
        ${Else}
          IfSilent silent ui
          silent:
            System::Call 'kernel32::AttachConsole(i -1)i.r0'
            ${If} $0 != 0
              System::Call 'kernel32::GetStdHandle(i -11)i.r0'
              System::call 'kernel32::SetConsoleTextAttribute(i r0, i 0x0004)' ; set red color
              FileWrite $0 "$(appRunning)$\n"
            ${EndIf}
            Abort
          ui:
            Abort "$(failedToKillApp)"
        ${EndIf}
      cancel:
        Abort "$(appRunning)"
  ${EndIf}
  app_check_done:
  ; The main app is gone at this point: it was not running, or the user agreed to stop it
  ; above. What else runs from the install goes too, without asking.
  ; Updating an install from before 0.5.0: killing its main process skipped the
  ; shell plugin's exit handler, so its Python sidecar keeps running until its own
  ; watchdog stops it (1-2 min).
  ; Meanwhile its exe and loaded libraries cannot be deleted, and its final
  ; save can write config.json again.
  !insertmacro StopLeftoverProcess "${SIDECARBINARYNAME}.exe"
  ; ADR-014, 2.5, 3: the main binary under its other name (when both ran, the check above
  ; stopped only the first), and the RVC worker under its names before and after ADR-014,
  ; whose files are replaced below and whose folder may move. The
  ; speech.cpp servers (speech.exe, llama-server.exe) have names other programs use too: they
  ; end with the app, which holds them in a job object that kills them when it closes.
  !insertmacro StopLeftoverProcess "${OTHERBINARYNAME}.exe"
  !insertmacro StopLeftoverProcess "vrct-rvc-worker.exe"
  !insertmacro StopLeftoverProcess "astarot-rvc-worker.exe"
  !insertmacro StopLeftoverProcess "astarot-voicevox-worker.exe"
!macroend

Function CheckAppIsRunning
  !insertmacro CheckIfAppIsRunning
FunctionEnd

Var /GLOBAL existing_install
Var install_started
Var upd_dir
Var upd_entry
; 1 when the staged package has no Python sidecar (0.5.0 and later) and an old one is left.
Var stale_sidecar
; 1 when the staged package has no SteamVR manifest (a version before it, /VERSION).
Var stale_steamvr_manifest
Var upd_find
Var upd_failed
; "1" when this install moves to $MoveTo once its files are in (Section Install).
Var move_pending
; What MoveInstallFolder did: moved, destination_not_empty, marker_failed or rename_failed.
Var move_result


Section Install
  StrCpy $install_started "1"
  ; Until the package says otherwise (install_ready).
  StrCpy $main_binary "${MAINBINARYNAME}"
  StrCpy $stale_binary "${OTHERBINARYNAME}"
  StrCpy $binary_renamed "0"
  ; ADR-014, 2.5: an install in the default folder up to 0.5.0 is updated where it is, and the
  ; folder moves to $MoveTo once the new files are in (MoveInstallFolder). That is when $INSTDIR
  ; is still $MoveTo: always in passive mode, and when the user kept it on the directory page.
  ; Another folder chosen there is installed into as before, and nothing moves.
  StrCpy $move_pending "0"
  StrCpy $move_result ""
  ${If} $MoveFrom != ""
    !insertmacro SameFolder "" "$INSTDIR" "$MoveTo" $0
    ${If} $0 == "1"
    ${AndIf} ${FileExists} "$MoveFrom\*.*"
      StrCpy $INSTDIR $MoveFrom
      StrCpy $move_pending "1"
    ${EndIf}
  ${EndIf}

  ; Remember whether this is an update before SetOutPath can create the
  ; directory.  A failed update must not remove an existing installation or
  ; user data that the installer did not create.
  StrCpy $existing_install "0"
  ${If} ${FileExists} "$INSTDIR\uninstall.exe"
  ${OrIf} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
  ${OrIf} ${FileExists} "$INSTDIR\${OTHERBINARYNAME}.exe"
  ${OrIf} ${FileExists} "$INSTDIR\config.json"
    StrCpy $existing_install "1"
  ${EndIf}

  Call CheckAppIsRunning

  ; A marker means a previous process stopped while replacing app files.
  ${If} ${FileExists} "$INSTDIR\.upd\committing"
    Call RollbackInstall
    ${IfThen} $upd_failed == "1" ${|} Abort ${|}
  ${EndIf}
  RMDir /r "$INSTDIR\.upd"
  ${If} ${FileExists} "$INSTDIR\.upd"
    Abort "Could not remove the previous update work folder: $INSTDIR\.upd"
  ${EndIf}
  ; Everything this run downloads goes into its own folder ($download_dir, .onInit).
  ClearErrors
  CreateDirectory "$download_dir"
  ${If} ${Errors}
    Abort "Could not create a folder for the download in the temporary-files folder"
  ${EndIf}

  !addplugindir "..\..\..\..\distribution\nsis\plugins\x86-unicode"
  ; 指定のURLからファイルをダウンロード
  ; The one app package. Releases up to 0.5 also had VRCT-VOX_cuda.zip (the same
  ; files since 0.5.0); /EDITION=gpu installs this package too, also with /VERSION.
  ; ADR-014, 2.10: it is ASTAROT.zip from 0.7.0. A release up to 0.6.x, which /VERSION may
  ; name, has it as VRCT-VOX.zip; tools/release_candidate.py keeps that name as a copy for a
  ; while, but only on the releases from 0.7.0.
  !define SOFTWARE_DOWNLOAD_FILENAME "ASTAROT.zip"
  !define OLD_SOFTWARE_DOWNLOAD_FILENAME "VRCT-VOX.zip"

  ; Free-space budget (MiB). The compressed archive is written to this
  ; run's folder in %TEMP% ($download_dir), the new tree to $INSTDIR\.upd\new.
  ; The old installation stays on disk until commit finishes. These are
  ; additional FREE-space budgets: the install drive needs DOWNLOAD + EXTRACT
  ; beyond the existing tree.
  ; Measured 2026-08: VRCT.zip ~485MB / ~1.5GB unpacked (0.4 with Python);
  ; 0.5.1's VRCT-VOX.zip is ~36MB / ~0.1GB unpacked. Values below add
  ; headroom and still cover /VERSION installs of 0.4 -- re-measure and bump
  ; them when the package grows.
  !define REQ_DOWNLOAD_MB 1024
  !define REQ_EXTRACT_MB 3072

  Var /GLOBAL i
  Var /GLOBAL cmder_dl
  Var /GLOBAL cmder_version
  Var /GLOBAL file_name
  Var /GLOBAL dl_retries
  Var /GLOBAL dl_transfer_id
  Var /GLOBAL dl_tick
  Var /GLOBAL dl_percent
  Var /GLOBAL dl_xfersize
  Var /GLOBAL release_revision
  Var /GLOBAL release_repo
  Var /GLOBAL effective_version
  Var /GLOBAL beta_marker_pos
  Var /GLOBAL req_dl_mb
  Var /GLOBAL req_extract_mb
  Var /GLOBAL dl_total
  Var /GLOBAL dl_parallel
  Var /GLOBAL dl_id0
  Var /GLOBAL dl_id1
  Var /GLOBAL dl_id2
  Var /GLOBAL dl_id3
  Var /GLOBAL package_hash_path
  Var /GLOBAL package_hash_id
  Var /GLOBAL package_hash_available
  Var /GLOBAL expected_package_hash
  Var /GLOBAL actual_package_hash
  ; "1" while the last attempt failed SHA-256 verification (the final message names it).
  Var /GLOBAL dl_hash_failed
  ; "1" when the next attempt may continue the single-connection file the last one left.
  Var /GLOBAL dl_resume
  ; Bytes the single-connection transfer had at the last look, for its stall watchdog.
  Var /GLOBAL dl_last_bytes
  StrCpy $file_name "${SOFTWARE_DOWNLOAD_FILENAME}"
  StrCpy $req_dl_mb ${REQ_DOWNLOAD_MB}
  StrCpy $req_extract_mb ${REQ_EXTRACT_MB}

  ; --- Pre-flight: refuse to start if either target volume is too small ---
  ; $TEMP holds the download; $INSTDIR\.upd holds the staged app alongside
  ; the old installation, and the archive while tar reads it. So the install
  ; volume needs both allocations whether or not $TEMP is on it.
  ; DriveSpace returns "" on failure -> treat as "unknown" and don't block.
  ${GetRoot} "$TEMP" $R0
  ${GetRoot} "$INSTDIR" $R1
  ${DriveSpace} "$R0\" "/D=F /S=M" $R2
  ${DriveSpace} "$R1\" "/D=F /S=M" $R3
  ${IfThen} $R2 == "" ${|} StrCpy $R2 -1 ${|}
  ${IfThen} $R3 == "" ${|} StrCpy $R3 -1 ${|}

  IntOp $R4 $req_dl_mb + $req_extract_mb
  ${If} $R0 == $R1
    ${If} $R2 >= 0
    ${AndIf} $R2 < $R4
      DetailPrint "Aborted: need $R4 MB free on $R0, only $R2 MB available"
      MessageBox MB_OK|MB_ICONSTOP "Not enough free disk space on drive $R0 to install ${PRODUCTNAME}.$\r$\n$\r$\nRequired: about $R4 MB$\r$\nAvailable: $R2 MB$\r$\n$\r$\nFree up space (or pick an install folder on another drive) and run the installer again." /SD IDOK
      Abort
    ${EndIf}
  ${Else}
    ${If} $R2 >= 0
    ${AndIf} $R2 < $req_dl_mb
      DetailPrint "Aborted: need $req_dl_mb MB free on TEMP drive $R0, only $R2 MB available"
      MessageBox MB_OK|MB_ICONSTOP "Not enough free space on the temporary-files drive $R0 to download the ${PRODUCTNAME} package.$\r$\n$\r$\nRequired: about $req_dl_mb MB$\r$\nAvailable: $R2 MB$\r$\n$\r$\nFree up space on $R0 and run the installer again." /SD IDOK
      Abort
    ${EndIf}
    ${If} $R3 >= 0
    ${AndIf} $R3 < $R4
      DetailPrint "Aborted: need $R4 MB free on install drive $R1, only $R3 MB available"
      MessageBox MB_OK|MB_ICONSTOP "Not enough free space on the install drive $R1 for ${PRODUCTNAME}.$\r$\n$\r$\nRequired: about $R4 MB$\r$\nAvailable: $R3 MB$\r$\n$\r$\nFree up space (or choose another drive) and run the installer again." /SD IDOK
      Abort
    ${EndIf}
  ${EndIf}

  ; A fork installer uses its own version unless /VERSION explicitly pins
  ; another fork tag. Never fetch a floating upstream payload.
  ${If} $TargetVersion != ""
    StrCpy $effective_version $TargetVersion
  ${Else}
    StrCpy $effective_version "${VERSION}"
  ${EndIf}
  StrCpy $release_revision "v$effective_version"
  ; Another version (/VERSION) from 0.0 to 0.6 has the package under its name of then. This
  ; installer's own version always has it under the new name, whatever its number.
  ${If} $effective_version != "${VERSION}"
    StrCpy $0 $effective_version 2
    ${If} $0 == "0."
      StrCpy $1 $effective_version "" 2
      ${StrLoc} $2 $1 "." ">"
      ${If} $2 != ""
        StrCpy $1 $1 $2
        IntOp $3 $1 + 0
        ${If} "$3" == "$1"
        ${AndIf} $3 < 7
          StrCpy $file_name "${OLD_SOFTWARE_DOWNLOAD_FILENAME}"
        ${EndIf}
      ${EndIf}
    ${EndIf}
  ${EndIf}
  StrCpy $cmder_dl "https://github.com/kein5/astarot/releases/download/$release_revision/$file_name"
  DetailPrint "Got URL : $cmder_dl"

  StrCpy $package_hash_path ""
  StrCpy $package_hash_available "0"

  ; Installing the release this installer came from: check the package against the
  ; hash built into the installer (see package-hashes.nsh at the top), not against a
  ; file on the same release page, which whoever can replace the package can replace too.
  !ifdef PACKAGE_SHA256
    ${If} $effective_version == "${VERSION}"
      StrCpy $expected_package_hash "${PACKAGE_SHA256}"
      StrCpy $package_hash_available "1"
      DetailPrint "Using the package checksum built into this installer"
      Goto package_hash_ready
    ${EndIf}
  !endif

  ; Another version (/VERSION), or a build without built-in hashes: every VRCT-VOX
  ; release publishes a SHA-256 sidecar next to each package. The sidecar comes from the same
  ; release page as the package, so it alone cannot catch both being replaced there. What keeps
  ; a published release's assets from being replaced is GitHub's immutable releases, turned on
  ; for this repository (issue #1018, docs/internals/release-candidates.md, "Another version
  ; installed with /VERSION").
  ; Download it before the large archive so a package can be rejected before
  ; extraction. Any failure, including a missing sidecar (HTTP 404), is fatal:
  ; continuing without it would skip the integrity check.
  StrCpy $package_hash_path "$download_dir\$file_name.sha256"
  Delete "$package_hash_path"
  DetailPrint "Downloading package checksum..."
  NScurl::http GET "$cmder_dl.sha256" "$package_hash_path" /TAG "package" /BACKGROUND /COMPLETETIMEOUT 30s /END
  Pop $package_hash_id
  NScurl::wait /ID $package_hash_id /END
  NScurl::query /ID $package_hash_id "@ERROR@"
  Pop $0
  ${If} $0 == "OK"
    ClearErrors
    FileOpen $0 "$package_hash_path" r
    IfErrors package_hash_file_invalid
    FileRead $0 $expected_package_hash
    IfErrors package_hash_read_invalid
    FileClose $0
    StrLen $1 $expected_package_hash
    ${If} $1 != 64
      Goto package_hash_invalid
    ${EndIf}
    StrCpy $package_hash_available "1"
    DetailPrint "Package checksum downloaded"
    Goto package_hash_ready
  ${EndIf}

  NScurl::query /ID $package_hash_id "@ERRORTYPE@|@ERRORCODE@"
  Pop $1
  DetailPrint "Could not download package checksum ($1)"
  Call StopPackageTransfers
  Delete "$package_hash_path"
  MessageBox MB_OK|MB_ICONSTOP "Could not download the package checksum. Installation was aborted to protect the integrity of the downloaded package." /SD IDOK
  Abort

  package_hash_file_invalid:
    Call StopPackageTransfers
    Delete "$package_hash_path"
    DetailPrint "Package checksum could not be read"
    MessageBox MB_OK|MB_ICONSTOP "The package checksum could not be read. Installation was aborted to protect the integrity of the downloaded package." /SD IDOK
    Abort

  package_hash_read_invalid:
    FileClose $0
    Call StopPackageTransfers
    Delete "$package_hash_path"
    DetailPrint "Package checksum could not be read"
    MessageBox MB_OK|MB_ICONSTOP "The package checksum could not be read. Installation was aborted to protect the integrity of the downloaded package." /SD IDOK
    Abort

  package_hash_invalid:
    Call StopPackageTransfers
    Delete "$package_hash_path"
    DetailPrint "Package checksum is invalid"
    MessageBox MB_OK|MB_ICONSTOP "The package checksum is invalid. Installation was aborted to protect the integrity of the downloaded package." /SD IDOK
    Abort

  package_hash_ready:

  ; The archive is unpacked with Windows' bundled bsdtar (see below). Bail out
  ; early with a clear message if it is missing rather than downloading GBs
  ; first only to fail at the end. This installer is 32-bit, so $SYSDIR is
  ; WOW64-redirected to SysWOW64 (no tar.exe there) -- disable redirection so
  ; the check and the later call both reach the real System32.
  ${DisableX64FSRedirection}
  ${If} ${FileExists} "$SYSDIR\tar.exe"
    StrCpy $R0 "ok"
  ${Else}
    StrCpy $R0 "missing"
  ${EndIf}
  ${EnableX64FSRedirection}
  ${If} $R0 == "missing"
    DetailPrint "Cannot continue: tar.exe is missing from System32 (requires Windows 10 1803 or later)"
    MessageBox MB_OK|MB_ICONSTOP "This installer needs the tar tool built into Windows 10 version 1803 (April 2018) and later.$\r$\n$\r$\nPlease update Windows, then run the installer again." /SD IDOK
    Abort
  ${EndIf}

  ; Probe the total size so the download can be split into byte ranges.
  ; $SYSDIR\curl.exe shares tar.exe's Windows baseline (checked above); if the
  ; probe fails, $dl_total stays "0" and a single stream is used instead.
  StrCpy $dl_total "0"
  ${DisableX64FSRedirection}
  ; Match the checksum request's 30s completion budget per attempt. Bound
  ; retry admission too (curl may finish one last attempt after that budget).
  nsExec::ExecToStack '"$SYSDIR\curl.exe" -sIL --fail --connect-timeout 10 --max-time 30 --retry 2 --retry-max-time 30 -o NUL -w "%header{content-length}" "$cmder_dl"'
  Pop $0
  Pop $1
  ${EnableX64FSRedirection}
  ${If} $0 == 0
    System::Int64Op $1 + 0        ; keep leading digits, drop any trailing CR/LF
    Pop $dl_total
  ${EndIf}

  ; Use the parallel path only when the size is known AND the download volume
  ; can clearly hold the parts + the reassembled archive + the extracted tree
  ; at once (2x archive during "copy /b" + the unpacked size + margin). On a
  ; tighter disk, or if any parallel part fails at runtime, we fall back to a
  ; single stream (1x archive) which the pre-flight check above already sized.
  StrCpy $dl_parallel "0"
  ${If} $dl_total != "0"
    ${GetRoot} "$TEMP" $R0
    ${DriveSpace} "$R0\" "/D=F /S=M" $R1
    System::Int64Op $dl_total / 524288      ; = 2 * archive size in MiB
    Pop $R2
    IntOp $R2 $R2 + $req_extract_mb
    IntOp $R2 $R2 + 1024                    ; margin
    ${If} $R1 != ""
    ${AndIf} $R1 > $R2
      StrCpy $dl_parallel "1"
    ${EndIf}
  ${EndIf}

  ; Download + extract is retried as a single unit: a transfer the downloader
  ; reports as OK can still be truncated (the HuggingFace CDN does this on
  ; multi-GB files), which only surfaces when the unpack fails. So on ANY
  ; failure (download error, tar error, a SHA-256 mismatch, or an incomplete
  ; staged package) we pull the archive again. Only a single-connection
  ; transfer that stalled or stopped keeps its file for the next attempt to
  ; continue (NScurl /RESUME): the SHA-256 check or the unpack catches a bad
  ; continuation, and the attempt after that starts from nothing.
  StrCpy $dl_retries 0
  StrCpy $dl_resume "0"
  install_attempt:
    Call StopPackageTransfers
    StrCpy $dl_hash_failed "0"
    RMDir /r "$INSTDIR\.upd\new"
    ${If} ${FileExists} "$INSTDIR\.upd\new"
      Abort "Could not empty the update staging folder: $INSTDIR\.upd\new"
    ${EndIf}
    ClearErrors
    CreateDirectory "$INSTDIR\.upd\new"
    IfErrors attempt_failed
    Delete "$INSTDIR\.upd\$file_name"
    ${If} $dl_resume != "1"
    ${OrIf} $dl_parallel == "1"
      Delete "$download_dir\$file_name"
    ${EndIf}
    StrCpy $dl_resume "0"
    Delete "$download_dir\$file_name.p0"
    Delete "$download_dir\$file_name.p1"
    Delete "$download_dir\$file_name.p2"
    Delete "$download_dir\$file_name.p3"

    ${If} $dl_parallel != "1"
      ; -------- Single connection (size unknown, tight disk, or retry) --------
      DetailPrint "Downloading $file_name..."
      NScurl::http GET "$cmder_dl" "$download_dir\$file_name" /INSIST /RESUME /TAG "package" /BACKGROUND /END
      Pop $dl_transfer_id
      StrCpy $dl_tick 0
      StrCpy $R4 0
      StrCpy $dl_last_bytes ""
      download_wait:
        Sleep 1000
        NScurl::query /ID $dl_transfer_id "@STATUS@"
        Pop $0
        ${If} $0 == "Complete"
          Goto single_download_done
        ${ElseIf} $0 == "Waiting"
        ${OrIf} $0 == "Running"
          ; The watchdog counts seconds without progress, not the whole transfer:
          ; a slow line may take hours over a large package.
          NScurl::query /ID $dl_transfer_id "@XFERSIZE_B@"
          Pop $1
          ${If} $1 != $dl_last_bytes
            StrCpy $dl_last_bytes $1
            StrCpy $R4 0
          ${Else}
            IntOp $R4 $R4 + 1
          ${EndIf}
          IntOp $dl_tick $dl_tick + 1
          ${If} $dl_tick >= 5
            StrCpy $dl_tick 0
            NScurl::query /ID $dl_transfer_id "@PERCENT@"
            Pop $dl_percent
            NScurl::query /ID $dl_transfer_id "@XFERSIZE@"
            Pop $dl_xfersize
            DetailPrint "Downloading $file_name... $dl_xfersize ($dl_percent%)"
          ${EndIf}
          ${If} $R4 >= 600
            DetailPrint "Download stalled for 10 minutes"
            StrCpy $dl_resume "1"
            Goto attempt_failed
          ${EndIf}
          Goto download_wait
        ${Else}
          DetailPrint "Download stopped with status $0"
          StrCpy $dl_resume "1"
          Goto attempt_failed
        ${EndIf}
      single_download_done:
      NScurl::wait /ID $dl_transfer_id /END
      NScurl::query /ID $dl_transfer_id "@ERROR@"
      Pop $0
      ${If} $0 != "OK"
        DetailPrint "Download failed ($0)"
        StrCpy $dl_resume "1"
        Goto attempt_failed
      ${EndIf}
    ${Else}
      ; -------- 4 byte ranges pulled concurrently, then reassembled --------
      ; $R0 = chunk, $R2 = 2*chunk (part2 start), $R3 = 3*chunk (part3 start),
      ; $R1 = scratch (range end), $R4 = watchdog tick. The last range is
      ; open-ended so it always covers the remainder.
      DetailPrint "Downloading $file_name (4 parallel connections)..."
      System::Int64Op $dl_total / 4
      Pop $R0
      System::Int64Op $R0 - 1
      Pop $R1
      NScurl::http GET "$cmder_dl" "$download_dir\$file_name.p0" /HEADER "Range: bytes=0-$R1" /INSIST /TAG "package" /BACKGROUND /END
      Pop $dl_id0
      System::Int64Op $R0 * 2
      Pop $R2
      System::Int64Op $R2 - 1
      Pop $R1
      NScurl::http GET "$cmder_dl" "$download_dir\$file_name.p1" /HEADER "Range: bytes=$R0-$R1" /INSIST /TAG "package" /BACKGROUND /END
      Pop $dl_id1
      System::Int64Op $R0 * 3
      Pop $R3
      System::Int64Op $R3 - 1
      Pop $R1
      NScurl::http GET "$cmder_dl" "$download_dir\$file_name.p2" /HEADER "Range: bytes=$R2-$R1" /INSIST /TAG "package" /BACKGROUND /END
      Pop $dl_id2
      NScurl::http GET "$cmder_dl" "$download_dir\$file_name.p3" /HEADER "Range: bytes=$R3-" /INSIST /TAG "package" /BACKGROUND /END
      Pop $dl_id3

      StrCpy $dl_tick 0
      StrCpy $R4 0
      par_wait:
        Sleep 1000
        IntOp $R4 $R4 + 1
        NScurl::query /ID $dl_id0 "@STATUS@"
        Pop $1
        NScurl::query /ID $dl_id1 "@STATUS@"
        Pop $2
        NScurl::query /ID $dl_id2 "@STATUS@"
        Pop $3
        NScurl::query /ID $dl_id3 "@STATUS@"
        Pop $4
        ; One completed error must cancel its siblings even while they run.
        ${If} $1 == "Complete"
          NScurl::query /ID $dl_id0 "@ERROR@"
          Pop $0
          ${IfThen} $0 != "OK" ${|} Goto par_failed ${|}
        ${EndIf}
        ${If} $2 == "Complete"
          NScurl::query /ID $dl_id1 "@ERROR@"
          Pop $0
          ${IfThen} $0 != "OK" ${|} Goto par_failed ${|}
        ${EndIf}
        ${If} $3 == "Complete"
          NScurl::query /ID $dl_id2 "@ERROR@"
          Pop $0
          ${IfThen} $0 != "OK" ${|} Goto par_failed ${|}
        ${EndIf}
        ${If} $4 == "Complete"
          NScurl::query /ID $dl_id3 "@ERROR@"
          Pop $0
          ${IfThen} $0 != "OK" ${|} Goto par_failed ${|}
        ${EndIf}
        ${If} $1 == "Aborted"
        ${OrIf} $2 == "Aborted"
        ${OrIf} $3 == "Aborted"
        ${OrIf} $4 == "Aborted"
          DetailPrint "A download connection was aborted"
          Goto par_failed
        ${EndIf}
        ${If} $R4 > 3600
          DetailPrint "Download timed out"
          Goto par_failed
        ${EndIf}
        IntOp $dl_tick $dl_tick + 1
        ${If} $dl_tick >= 3
          StrCpy $dl_tick 0
          NScurl::query /ID $dl_id0 "@XFERSIZE_B@"
          Pop $5
          NScurl::query /ID $dl_id1 "@XFERSIZE_B@"
          Pop $6
          System::Int64Op $5 + $6
          Pop $5
          NScurl::query /ID $dl_id2 "@XFERSIZE_B@"
          Pop $6
          System::Int64Op $5 + $6
          Pop $5
          NScurl::query /ID $dl_id3 "@XFERSIZE_B@"
          Pop $6
          System::Int64Op $5 + $6
          Pop $5
          System::Int64Op $5 / 1048576
          Pop $7
          System::Int64Op $5 * 100
          Pop $8
          System::Int64Op $8 / $dl_total
          Pop $8
          System::Int64Op $dl_total / 1048576
          Pop $9
          DetailPrint "Downloading $file_name... $7 / $9 MB ($8%)"
        ${EndIf}
        StrCmp "$1$2$3$4" "CompleteCompleteCompleteComplete" par_done 0
        Goto par_wait
      par_done:
      NScurl::query /ID $dl_id0 "@ERROR@"
      Pop $1
      NScurl::query /ID $dl_id1 "@ERROR@"
      Pop $2
      NScurl::query /ID $dl_id2 "@ERROR@"
      Pop $3
      NScurl::query /ID $dl_id3 "@ERROR@"
      Pop $4
      ${If} $1 != "OK"
      ${OrIf} $2 != "OK"
      ${OrIf} $3 != "OK"
      ${OrIf} $4 != "OK"
        DetailPrint "Parallel download failed ($1 / $2 / $3 / $4)"
        Goto par_failed
      ${EndIf}
      NScurl::wait /TAG "package" /END
      DetailPrint "Combining parts..."
      nsExec::ExecToLog 'cmd /c copy /b "$download_dir\$file_name.p0"+"$download_dir\$file_name.p1"+"$download_dir\$file_name.p2"+"$download_dir\$file_name.p3" "$download_dir\$file_name"'
      Pop $0
      ${If} $0 != 0
        DetailPrint "Could not combine downloaded parts (exit $0)"
        Goto par_failed
      ${EndIf}
      Delete "$download_dir\$file_name.p0"
      Delete "$download_dir\$file_name.p1"
      Delete "$download_dir\$file_name.p2"
      Delete "$download_dir\$file_name.p3"
      Goto par_ok
    par_failed:
      ; A parallel part failed (often disk-write pressure from 4 concurrent
      ; writers). Drop to a single connection for the remaining attempts.
      DetailPrint "Retrying with a single connection..."
      StrCpy $dl_parallel "0"
      Goto attempt_failed
    par_ok:
    ${EndIf}

    ${If} $package_hash_available == "1"
      NScurl::sha256 -file "$download_dir\$file_name"
      Pop $actual_package_hash
      ${If} $actual_package_hash != $expected_package_hash
        ; A truncated transfer fails here, before any unpack: pull it again like
        ; any other failure. One short part of a parallel download is the
        ; usual cause, so the next attempts use a single connection.
        DetailPrint "Package SHA-256 mismatch"
        StrCpy $dl_hash_failed "1"
        StrCpy $dl_parallel "0"
        Goto attempt_failed
      ${EndIf}
      DetailPrint "Package SHA-256 verified"
    ${EndIf}
    ${IfThen} $package_hash_path != "" ${|} Delete "$package_hash_path" ${|}

    DetailPrint "Extracting $file_name ..."
    ; NSIS unzip plugins (nsisunz, and Nsis7z regardless of its embedded 7-Zip
    ; version) use 32-bit file I/O in their glue code and silently fail on
    ; multi-GB archives -- that is what broke the GPU install. Shell out to
    ; Windows' bundled bsdtar instead: a real 64-bit process that reads Zip64
    ; and returns a usable exit code. Verified on VRCT_cuda.zip (Zip64, 4985
    ; entries, ~5.8GB unpacked). -v prints each file as it is written so the
    ; details view scrolls during extraction instead of sitting on
    ; "Extracting ..." until done.
    ;
    ; tar.exe converts its arguments to the ANSI code page. A character outside
    ; it (a Japanese user name on an English Windows, for example) becomes "?",
    ; and tar can open neither the archive nor a -C folder. The working
    ; directory is no argument and stays Unicode, so run tar inside the staging
    ; folder and pass only a relative ASCII path. $file_name is ASCII, and the
    ; archive sits beside that folder for this step. Rename also moves a file
    ; to another volume; the pre-flight check budgets for it there.
    ClearErrors
    Rename "$download_dir\$file_name" "$INSTDIR\.upd\$file_name"
    IfErrors attempt_failed
    StrCpy $0 "not started"
    ClearErrors
    SetOutPath "$INSTDIR\.upd\new"
    ${IfNot} ${Errors}
      ${DisableX64FSRedirection}
      nsExec::ExecToLog '"$SYSDIR\tar.exe" -xvf "..\$file_name"'
      Pop $0
      ${EnableX64FSRedirection}
    ${EndIf}
    ; Never hold a working directory inside the tree being replaced.
    SetOutPath "$TEMP"
    ; The package's main binary: this version's name, or the other one in a package of a version
    ; from before or after ADR-014's step 6 (/VERSION).
    StrCpy $main_binary ""
    ${If} ${FileExists} "$INSTDIR\.upd\new\${MAINBINARYNAME}.exe"
      StrCpy $main_binary "${MAINBINARYNAME}"
      StrCpy $stale_binary "${OTHERBINARYNAME}"
    ${ElseIf} ${FileExists} "$INSTDIR\.upd\new\${OTHERBINARYNAME}.exe"
      StrCpy $main_binary "${OTHERBINARYNAME}"
      StrCpy $stale_binary "${MAINBINARYNAME}"
    ${EndIf}
    ${If} $0 == 0
    ${AndIf} $main_binary != ""
    ${AndIf} ${FileExists} "$INSTDIR\.upd\new\_internal\*.*"
      Delete "$INSTDIR\.upd\$file_name"
      Goto install_ready
    ${EndIf}
    StrCpy $main_binary "${MAINBINARYNAME}"
    StrCpy $stale_binary "${OTHERBINARYNAME}"
    DetailPrint "Unpack failed (tar exit $0; $INSTDIR\.upd\new package incomplete) -- archive likely corrupt"
    ; Retries work from this run's folder, and the kept .bad archive goes from there to $TEMP.
    Rename "$INSTDIR\.upd\$file_name" "$download_dir\$file_name"

  attempt_failed:
    Call StopPackageTransfers
    IntOp $dl_retries $dl_retries + 1
    ${If} $dl_retries < 3
      DetailPrint "Retrying download + unpack ($dl_retries/3)..."
      Goto install_attempt
    ${EndIf}
    ${If} $dl_hash_failed == "1"
      ; A package that fails verification is not kept.
      Delete "$download_dir\$file_name"
      DetailPrint "Giving up after 3 attempts: package SHA-256 mismatch"
      Call CleanupFailedInstall
      MessageBox MB_OK|MB_ICONSTOP "The downloaded package failed SHA-256 verification. Installation was aborted." /SD IDOK
      Abort
    ${EndIf}
    ; Keep the last (bad) archive instead of deleting it, so the failure can
    ; be diagnosed from %TEMP%.
    Delete "$TEMP\$file_name.bad"
    Rename "$download_dir\$file_name" "$TEMP\$file_name.bad"
    DetailPrint "Giving up after 3 attempts; kept archive at $TEMP\$file_name.bad"
    Call CleanupFailedInstall
    MessageBox MB_OK|MB_ICONSTOP "Could not download and unpack $file_name after 3 attempts.$\r$\n$\r$\nYour connection may be unstable or the disk may be full. The last download was kept for troubleshooting at:$\r$\n$TEMP\$file_name.bad$\r$\n$\r$\nPlease try again later." /SD IDOK
    Abort

  install_ready:
  ; The archive is no longer needed once it is unpacked; reclaim the space with
  ; this run's download folder, and the space of an archive an earlier failed
  ; install kept (several GB for the CUDA package of 0.4 and earlier).
  RMDir /r "$download_dir"
  Delete "$TEMP\$file_name.bad"

  ; Downloads can take hours; check again immediately before changing files.
  Call CheckAppIsRunning
  ${If} $deferred_kind == "wix"
    ClearErrors
    ExecWait '$deferred_uninstall' $0
    ${IfThen} ${Errors} ${|} StrCpy $0 2 ${|}
    ${If} $0 != 0
      MessageBox MB_OK|MB_ICONEXCLAMATION "$(unableToUninstall)" /SD IDOK
      Abort
    ${EndIf}
  ${EndIf}

  ; A package from 0.5.0 on has no sidecar; an older one (the version picker) still ships it.
  StrCpy $stale_sidecar "0"
  ${IfNot} ${FileExists} "$INSTDIR\.upd\new\${SIDECARBINARYNAME}.exe"
    StrCpy $stale_sidecar "1"
  ${EndIf}
  StrCpy $stale_steamvr_manifest "0"
  ${IfNot} ${FileExists} "$INSTDIR\.upd\new\${STEAMVRMANIFEST}"
    StrCpy $stale_steamvr_manifest "1"
  ${EndIf}

  ClearErrors
  CreateDirectory "$INSTDIR\.upd\old"
  CreateDirectory "$INSTDIR\.upd\add"
  CreateDirectory "$INSTDIR\.upd\discard"
  IfErrors commit_failed
  FileOpen $0 "$INSTDIR\.upd\committing" w
  IfErrors commit_failed
  FileClose $0
  IfErrors commit_failed

  ${If} ${FileExists} "$INSTDIR\uninstall.exe"
    ClearErrors
    Rename "$INSTDIR\uninstall.exe" "$INSTDIR\.upd\old\uninstall.exe"
    IfErrors commit_failed
  ${Else}
    ; WriteUninstaller also creates an app-owned entry on a fresh install.
    ClearErrors
    FileOpen $0 "$INSTDIR\.upd\add\uninstall.exe" w
    IfErrors commit_failed
    FileClose $0
    IfErrors commit_failed
  ${EndIf}
  ${If} ${FileExists} "$INSTDIR\update.exe"
    ClearErrors
    Rename "$INSTDIR\update.exe" "$INSTDIR\.upd\old\update.exe"
    IfErrors commit_failed
  ${EndIf}

  ; Replace the executable first, making dependency-rename failures exercise
  ; rollback of an already replaced executable as well.
  StrCpy $upd_entry "$main_binary.exe"
  Call CommitStagedEntry
  ${IfThen} $upd_failed == "1" ${|} Goto commit_failed ${|}
  commit_next:
    StrCpy $upd_dir "$INSTDIR\.upd\new"
    Call FirstUpdateEntry
    ${IfThen} $upd_failed == "1" ${|} Goto commit_failed ${|}
    StrCmp $upd_entry "" commit_done
    Call CommitStagedEntry
    ${IfThen} $upd_failed == "1" ${|} Goto commit_failed ${|}
    Goto commit_next
  commit_done:

  ClearErrors
  WriteUninstaller "$INSTDIR\uninstall.exe"
  IfErrors commit_failed

  ; Retire the marker before old-location uninstall/registry side effects:
  ; if its deletion fails, rollback still has the complete previous state.
  ; Once it is gone, leftovers are safe to remove on the next run.
  ClearErrors
  Delete "$INSTDIR\.upd\committing"
  IfErrors commit_failed
  RMDir /r "$INSTDIR\.upd"
  ; Up to 0.4 the package carried the Python sidecar beside the app. A package without it
  ; leaves the old one in place through the commit above; it is no longer used.
  ${If} $stale_sidecar == "1"
    Delete "$INSTDIR\${SIDECARBINARYNAME}.exe"
  ${EndIf}
  ; A package without the SteamVR manifest leaves the one of the version it replaced. Its binary
  ; does not know --steamvr-unregister, and the uninstaller runs the binary only beside a manifest.
  ${If} $stale_steamvr_manifest == "1"
    Delete "$INSTDIR\${STEAMVRMANIFEST}"
  ${EndIf}
  ; ADR-014, 2.5, 7 and 8: the commit above replaced only what the package has, so the main
  ; binary under the other name (vrct-vox.exe of an install up to 0.6.x) is still there. It goes
  ; once the shortcuts lead to the package's binary (below).
  ${If} ${FileExists} "$INSTDIR\$stale_binary.exe"
    StrCpy $binary_renamed "1"
  ${EndIf}

  ; An in-place NSIS uninstall would delete the newly committed app. When
  ; moving locations, uninstall only after the replacement is ready, and
  ; before writing the registry keys that the old uninstaller removes.
  ; An unknown location may be $INSTDIR, and UninstallString may name the
  ; uninstaller just written there, so leave that old install alone.
  ${If} $deferred_kind == "nsis"
  ${AndIf} $deferred_location != ""
  ${AndIf} $deferred_uninstall != ""
  ${AndIf} $deferred_location != $INSTDIR
    ClearErrors
    ExecWait '$deferred_uninstall /P _?=$deferred_location' $0
    ${IfThen} ${Errors} ${|} StrCpy $0 2 ${|}
    ${If} $0 != 0
      DetailPrint "$(unableToUninstall)"
      MessageBox MB_OK|MB_ICONEXCLAMATION "$(unableToUninstall)" /SD IDOK
    ${Else}
      StrCpy $0 $deferred_uninstall 1
      ${IfThen} $0 == '"' ${|} StrCpy $deferred_uninstall $deferred_uninstall -1 1 ${|}
      Delete "$deferred_uninstall"
      RMDir "$deferred_location"
    ${EndIf}
  ${EndIf}

  ; The new files are in. ADR-014, 2.5: now the install in the default folder up to 0.5.0 moves.
  ${If} $move_pending == "1"
    Call MoveInstallFolder
    DetailPrint "Install folder: $move_result"
  ${EndIf}
  ; 2.5, 7: an install that came from the default folder up to 0.5.0 and is in the new one,
  ; moved now or by a run that stopped before it got this far, has its shortcuts pointed there
  ; first. The keys below then record where the install is, moved or not. A run that stops in
  ; between leaves keys that bring the next update back here.
  ; 2.5, 8: so has an install whose main binary had the other name. Its binary under that name
  ; goes only after this, so that a run that stops in between finds it at the next update and
  ; points the shortcuts again.
  StrCpy $0 "0"
  ${If} $MoveFrom != ""
    !insertmacro SameFolder "" "$INSTDIR" "$MoveTo" $0
  ${EndIf}
  ${If} $0 == "1"
  ${OrIf} $binary_renamed == "1"
    ; A shortcut's working directory.
    SetOutPath "$INSTDIR"
    Call RepointShortcuts
  ${EndIf}
  ${If} $binary_renamed == "1"
    Delete "$INSTDIR\$stale_binary.exe"
    ; Removed at the next update when something still holds it.
    ${If} ${FileExists} "$INSTDIR\$stale_binary.exe"
      DetailPrint "Main binary under the other name: not removed"
    ${EndIf}
  ${EndIf}

  ; Save $INSTDIR in registry for future installations
  WriteRegStr SHCTX "${MANUPRODUCTKEY}" "" $INSTDIR

  !if "${INSTALLMODE}" == "both"
    ; Save install mode to be selected by default for the next installation such as updating
    ; or when uninstalling
    WriteRegStr SHCTX "${UNINSTKEY}" $MultiUser.InstallMode 1
  !endif

  ; Save current MAINBINARYNAME for future updates from v2 updater: the package's own.
  WriteRegStr SHCTX "${UNINSTKEY}" "MainBinaryName" "$main_binary.exe"

  ; Registry information for add/remove programs
  WriteRegStr SHCTX "${UNINSTKEY}" "DisplayName" "${PRODUCTNAME}"
  WriteRegStr SHCTX "${UNINSTKEY}" "DisplayIcon" "$\"$INSTDIR\$main_binary.exe$\""
  ; The version installed, which /VERSION may make another than this installer's own.
  WriteRegStr SHCTX "${UNINSTKEY}" "DisplayVersion" "$effective_version"
  WriteRegStr SHCTX "${UNINSTKEY}" "Publisher" "${MANUFACTURER}"
  WriteRegStr SHCTX "${UNINSTKEY}" "InstallLocation" "$\"$INSTDIR$\""
  WriteRegStr SHCTX "${UNINSTKEY}" "UninstallString" "$\"$INSTDIR\uninstall.exe$\""
  WriteRegDWORD SHCTX "${UNINSTKEY}" "NoModify" "1"
  WriteRegDWORD SHCTX "${UNINSTKEY}" "NoRepair" "1"
  WriteRegDWORD SHCTX "${UNINSTKEY}" "EstimatedSize" "${ESTIMATEDSIZE}"
  ; ADR-014, 2.5, 6: the keys up to 0.6.x go only now that the new ones record this install.
  Call RemoveOldKeys

  ; Preserve the shortcut working directory after staging and cleanup.
  SetOutPath "$INSTDIR"

  ; Create start menu shortcut (GUI)
  !insertmacro MUI_STARTMENU_WRITE_BEGIN Application
    Call CreateStartMenuShortcut
  !insertmacro MUI_STARTMENU_WRITE_END

  ; Create shortcuts for silent and passive installers, which
  ; can be disabled by passing `/NS` flag
  ; GUI installer has buttons for users to control creating them
  IfSilent check_ns_flag 0
  ${IfThen} $PassiveMode == 1 ${|} Goto check_ns_flag ${|}
  Goto shortcuts_done
  check_ns_flag:
    ; An update does not bring back shortcuts the user removed.
    ${IfThen} $UpdateMode == 1 ${|} Goto shortcuts_done ${|}
    ${GetOptions} $CMDLINE "/NS" $R0
    IfErrors 0 shortcuts_done
      Call CreateDesktopShortcut
      Call CreateStartMenuShortcut
  shortcuts_done:
  ${If} $existing_install == "1"
    Call MigrateOldShortcuts
  ${EndIf}

  Goto install_finished
  commit_failed:
    Call CleanupFailedInstall
    MessageBox MB_OK|MB_ICONSTOP "Could not replace the application files. Installation was aborted." /SD IDOK
    Abort
  install_finished:
  ; Auto close this page for passive mode
  ${IfThen} $PassiveMode == 1 ${|} SetAutoClose true ${|}
SectionEnd

Function StopPackageTransfers
  NScurl::cancel /TAG "package"
  ; Also runs from .onInstFailed, where no progress bar should appear.
  NScurl::wait /TAG "package" /SILENT /END
FunctionEnd

; Return one entry, closing the enumeration before callers rename anything.
Function FirstUpdateEntry
  StrCpy $upd_failed "0"
  StrCpy $upd_entry ""
  ClearErrors
  FindFirst $upd_find $upd_entry "$upd_dir\*.*"
  IfErrors update_find_failed
  update_find_next:
    StrCmp $upd_entry "." update_find_skip
    StrCmp $upd_entry ".." update_find_skip
    Goto update_find_done
  update_find_skip:
    FindNext $upd_find $upd_entry
    IfErrors update_find_empty
    Goto update_find_next
  update_find_empty:
    StrCpy $upd_entry ""
  update_find_done:
    FindClose $upd_find
    Return
  update_find_failed:
    StrCpy $upd_failed "1"
FunctionEnd

Function CommitStagedEntry
  StrCpy $upd_failed "0"
  ClearErrors
  ${If} ${FileExists} "$INSTDIR\$upd_entry"
    Rename "$INSTDIR\$upd_entry" "$INSTDIR\.upd\old\$upd_entry"
    IfErrors commit_entry_failed
  ${Else}
    FileOpen $0 "$INSTDIR\.upd\add\$upd_entry" w
    IfErrors commit_entry_failed
    FileClose $0
    IfErrors commit_entry_failed
  ${EndIf}
  ClearErrors
  Rename "$INSTDIR\.upd\new\$upd_entry" "$INSTDIR\$upd_entry"
  IfErrors commit_entry_failed
  Return
  commit_entry_failed:
    StrCpy $upd_failed "1"
FunctionEnd

Function DiscardInstalledEntry
  StrCpy $upd_failed "0"
  ${If} ${FileExists} "$INSTDIR\$upd_entry"
    ; A previous rollback may have stopped after a discard rename.
    RMDir /r "$INSTDIR\.upd\discard\$upd_entry"
    Delete "$INSTDIR\.upd\discard\$upd_entry"
    ClearErrors
    Rename "$INSTDIR\$upd_entry" "$INSTDIR\.upd\discard\$upd_entry"
    IfErrors discard_failed
  ${EndIf}
  Return
  discard_failed:
    StrCpy $upd_failed "1"
FunctionEnd

Function RollbackInstall
  StrCpy $upd_failed "0"
  ; Never hold a working directory inside the tree being removed.
  SetOutPath "$TEMP"
  CreateDirectory "$INSTDIR\.upd\discard"
  rollback_add:
    StrCpy $upd_dir "$INSTDIR\.upd\add"
    Call FirstUpdateEntry
    ${IfThen} $upd_failed == "1" ${|} Goto rollback_failed ${|}
    StrCmp $upd_entry "" rollback_old
    Call DiscardInstalledEntry
    ${IfThen} $upd_failed == "1" ${|} Goto rollback_failed ${|}
    ClearErrors
    Delete "$INSTDIR\.upd\add\$upd_entry"
    IfErrors rollback_failed
    Goto rollback_add
  rollback_old:
    StrCpy $upd_dir "$INSTDIR\.upd\old"
    Call FirstUpdateEntry
    ${IfThen} $upd_failed == "1" ${|} Goto rollback_failed ${|}
    StrCmp $upd_entry "" rollback_done
    Call DiscardInstalledEntry
    ${IfThen} $upd_failed == "1" ${|} Goto rollback_failed ${|}
    ClearErrors
    Rename "$INSTDIR\.upd\old\$upd_entry" "$INSTDIR\$upd_entry"
    IfErrors rollback_failed
    Goto rollback_old
  rollback_done:
    ClearErrors
    Delete "$INSTDIR\.upd\committing"
    IfErrors rollback_failed
    RMDir /r "$INSTDIR\.upd"
    Return
  rollback_failed:
    StrCpy $upd_failed "1"
    DetailPrint "Could not restore the previous installation; keep $INSTDIR\.upd"
    MessageBox MB_OK|MB_ICONSTOP "Could not restore all previous application files.$\r$\n$\r$\nThe remaining previous files are in:$\r$\n$INSTDIR\.upd\old$\r$\n$\r$\nClose applications using these files and run this installer again. Do not delete the .upd folder." /SD IDOK
FunctionEnd

Function CleanupFailedInstall
  Call StopPackageTransfers
  ; This run's downloads are its own, whenever it stops. The .bad archive stays in $TEMP for
  ; diagnostics.
  RMDir /r "$download_dir"
  ; EarlyChecks/WebView2 can abort before this invocation owns any work files.
  ${IfThen} $install_started != "1" ${|} Return ${|}
  ${If} ${FileExists} "$INSTDIR\.upd\committing"
    Call RollbackInstall
  ${Else}
    StrCpy $upd_failed "0"
  ${EndIf}
  ${IfThen} $upd_failed == "1" ${|} Return ${|}
  ; Extraction only touches staging; a failed commit restores app-owned entries.
  SetOutPath "$TEMP"
  RMDir /r "$INSTDIR\.upd"
  ${If} $existing_install == "1"
    DetailPrint "Existing installation preserved after failure"
  ${Else}
    RMDir "$INSTDIR"
  ${EndIf}
FunctionEnd

Function .onInstFailed
  Call CleanupFailedInstall
FunctionEnd

Function .onInstSuccess
  ; Check for `/R` flag only in silent and passive installers because
  ; GUI installer has a toggle for the user to (re)start the app
  IfSilent check_r_flag 0
  ${IfThen} $PassiveMode == 1 ${|} Goto check_r_flag ${|}
  Goto run_done
  check_r_flag:
    ${GetOptions} $CMDLINE "/R" $R0
    IfErrors run_done 0
      ${GetOptions} $CMDLINE "/ARGS" $R0
      ; ADR-014, 2.5, 8: the binary just installed, under its new name after the rename.
      nsis_tauri_utils::RunAsUser "$INSTDIR\$main_binary.exe" "$R0"
  run_done:

  ; インストーラで選んだ UI 言語を config.json に直接書き込まない。
  ; config.json は Python 側が UTF-8 (BOM無し、ensure_ascii=False) で書くため
  ; 日本語等の非ASCII文字を含み得るが、NSIS の nsJSON プラグインでこれを
  ; 読み込むと実機で確実にパース失敗することを診断ログで確認した
  ; (2026-08-21)。そのため NSIS 側では JSON を一切パースせず、選択言語
  ; コード (常に ASCII: en/ja/ko/zh-Hant/zh-Hans) だけを書いた単純なテキスト
  ; マーカーファイルを置く。実際の config.json への反映は起動時に Python 側
  ; (config.py の load_config) が行う — 既に動作実績のある json 読み書き
  ; パスをそのまま使えるため、エンコーディング起因の失敗が起こらない。
  ; An update skipped the language page: keep the app's own setting.
  ${If} $UpdateMode != 1
    FileOpen $0 "$INSTDIR\installer_language.txt" w
    FileWrite $0 "$SelectedLangage"
    FileClose $0
  ${EndIf}
FunctionEnd

Function un.onInit
  !insertmacro SetContext

  !if "${INSTALLMODE}" == "both"
    !insertmacro MULTIUSER_UNINIT
  !endif

  !insertmacro MUI_UNGETLANGUAGE
FunctionEnd

!macro DeleteAppUserModelId
  !insertmacro ComHlpr_CreateInProcInstance ${CLSID_DestinationList} ${IID_ICustomDestinationList} r1 ""
  ${If} $1 P<> 0
    ${ICustomDestinationList::DeleteList} $1 '("${BUNDLEID}")'
    ${IUnknown::Release} $1 ""
  ${EndIf}
  !insertmacro ComHlpr_CreateInProcInstance ${CLSID_ApplicationDestinations} ${IID_IApplicationDestinations} r1 ""
  ${If} $1 P<> 0
    ${IApplicationDestinations::SetAppID} $1 '("${BUNDLEID}")i.r0'
    ${If} $0 >= 0
      ${IApplicationDestinations::RemoveAllDestinations} $1 ''
    ${EndIf}
    ${IUnknown::Release} $1 ""
  ${EndIf}
!macroend

; From https://stackoverflow.com/a/42816728/16993372
!macro UnpinShortcut shortcut
  !insertmacro ComHlpr_CreateInProcInstance ${CLSID_StartMenuPin} ${IID_IStartMenuPinnedList} r0 ""
  ${If} $0 P<> 0
      System::Call 'SHELL32::SHCreateItemFromParsingName(ws, p0, g "${IID_IShellItem}", *p0r1)' "${shortcut}"
      ${If} $1 P<> 0
          ${IStartMenuPinnedList::RemoveFromList} $0 '(r1)'
          ${IUnknown::Release} $1 ""
      ${EndIf}
      ${IUnknown::Release} $0 ""
  ${EndIf}
!macroend

; ADR-013: the API keys of a settings folder are in the Windows Credential Manager, each a generic
; credential named <prefix>/<store_id>/<entry>: ASTAROT, or VRCT-VOX as 0.6.0 named them
; (credentials::WINDOWS_PREFIX in native/app-identity, which a test keeps in step with these).
; <store_id> is the "store_id" of secrets.json: 16 lowercase hex digits made for that folder only.
; Another folder (another install, or ASTAROT_CONFIG_DIR) has another id, so its keys stay.
!define CREDENTIALPREFIX "ASTAROT"
!define OLDCREDENTIALPREFIX "VRCT-VOX"
Var store_id
; "1" when some of this folder's credentials could not be removed.
Var keys_left
!ifdef LANG_ENGLISH
  LangString keysLeft ${LANG_ENGLISH} "Some API keys of ${PRODUCTNAME} could not be removed, so secrets.json stays in $INSTDIR to remove them later. Install ${PRODUCTNAME} into the same folder and uninstall it again with the application data, or open Credential Manager, choose Windows Credentials, and remove the entries whose names start with ${CREDENTIALPREFIX}/$store_id/ or ${OLDCREDENTIALPREFIX}/$store_id/."
!endif
!ifdef LANG_JAPANESE
  LangString keysLeft ${LANG_JAPANESE} "${PRODUCTNAME}のAPIキーの一部を削除できなかったので、あとで削除し直せるように$INSTDIRにsecrets.jsonを残しました。同じフォルダーにもう一度インストールしてからアプリケーションデータごとアンインストールするか、資格情報マネージャーの「Windows資格情報」で、名前が${CREDENTIALPREFIX}/$store_id/か${OLDCREDENTIALPREFIX}/$store_id/で始まる項目を削除してください。"
!endif

; Drops the spaces and tabs at the start of ${text}. Uses $R9.
!macro SkipBlanks text
  ${Do}
    StrCpy $R9 ${text} 1
    ${If} $R9 S!= " "
    ${AndIf} $R9 S!= "$\t"
      ${ExitDo}
    ${EndIf}
    StrCpy ${text} ${text} "" 1
  ${Loop}
!macroend

; Pops a string and pushes "1" when it is 16 lowercase hex digits, as the app makes a store id
; (valid_store_id in native/core/src/config/secrets.rs), else "0".
Function un.IsStoreId
  Exch $0
  Push $1
  Push $2
  Push $3
  Push $4
  Push $5
  StrCpy $5 "0"
  StrLen $1 $0
  ${If} $1 = 16
    StrCpy $5 "1"
    StrCpy $1 0
    ${DoWhile} $1 < 16
      StrCpy $2 $0 1 $1
      StrCpy $3 0
      ${DoWhile} $3 < 16
        StrCpy $4 "0123456789abcdef" 1 $3
        ${If} $4 S== $2
          ${ExitDo}
        ${EndIf}
        IntOp $3 $3 + 1
      ${Loop}
      ${If} $3 = 16
        StrCpy $5 "0"
        ${ExitDo}
      ${EndIf}
      IntOp $1 $1 + 1
    ${Loop}
  ${EndIf}
  StrCpy $0 $5
  Pop $5
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Exch $0
FunctionEnd

; Sets $store_id from $INSTDIR\secrets.json, or to "" when the file has no valid one. The app
; writes the file with one key per line (to_python_json in native/core/src/config), so the line
; with the id is read whole even when the encrypted entries before it are longer than an NSIS
; string: FileRead stops at the end of a line, and the next read starts the next one.
Function un.ReadStoreId
  Push $0
  Push $1
  Push $2
  Push $3
  Push $R9
  StrCpy $store_id ""
  ClearErrors
  FileOpen $0 "$INSTDIR\secrets.json" r
  ${IfNot} ${Errors}
    ${Do}
      ClearErrors
      FileRead $0 $1
      ${If} ${Errors}
        ${ExitDo}
      ${EndIf}
      !insertmacro SkipBlanks $1
      StrCpy $2 $1 10
      ${If} $2 S== '"store_id"'
        StrCpy $1 $1 "" 10
        !insertmacro SkipBlanks $1
        StrCpy $2 $1 1
        ${If} $2 S== ":"
          StrCpy $1 $1 "" 1
          !insertmacro SkipBlanks $1
          ; "<16 hex digits>"
          StrCpy $2 $1 1
          StrCpy $3 $1 1 17
          ${If} $2 S== '"'
          ${AndIf} $3 S== '"'
            StrCpy $2 $1 16 1
            Push $2
            Call un.IsStoreId
            Pop $3
            ${If} $3 == "1"
              StrCpy $store_id $2
            ${EndIf}
          ${EndIf}
        ${EndIf}
        ${ExitDo}
      ${EndIf}
    ${Loop}
    FileClose $0
  ${EndIf}
  Pop $R9
  Pop $3
  Pop $2
  Pop $1
  Pop $0
FunctionEnd

; Removes the generic credentials named ${prefix}/$store_id/<entry> and sets $keys_left to "1"
; when some of them stay. Each name is compared again, beside the enumeration's filter, before
; it goes. Uses $0-$9.
!macro DeleteCredentials prefix
  System::Call 'advapi32::CredEnumerateW(w "${prefix}/$store_id/*", i 0, *i .r1, *p .r2) i .r0 ?e'
  Pop $3
  ${If} $0 <> 0
    StrCpy $4 0
    ${DoWhile} $4 < $1
      IntOp $5 $4 * ${NSIS_PTR_SIZE}
      IntPtrOp $5 $2 + $5
      System::Call '*$5(p .r6)'
      ; CREDENTIALW: Flags, Type, TargetName.
      System::Call '*$6(i .r7, i .r8, w .r9)'
      StrLen $7 "${prefix}/$store_id/"
      StrCpy $5 $9 $7
      ${If} $8 = 1 ; CRED_TYPE_GENERIC
      ${AndIf} $5 == "${prefix}/$store_id/"
        System::Call 'advapi32::CredDeleteW(w r9, i 1, i 0) i .r7 ?e'
        Pop $3
        ${If} $7 = 0
        ${AndIf} $3 <> 1168 ; ERROR_NOT_FOUND: gone already
          StrCpy $keys_left "1"
        ${EndIf}
      ${EndIf}
      IntOp $4 $4 + 1
    ${Loop}
    System::Call 'advapi32::CredFree(p r2)'
  ${ElseIf} $3 <> 1168 ; ERROR_NOT_FOUND: there are none
    StrCpy $keys_left "1"
  ${EndIf}
!macroend

; The keys of this folder, in both names. Without a store id there is nothing to remove: the
; app makes the id when it keeps the first key in the Credential Manager.
Function un.DeleteStoredKeys
  Call un.ReadStoreId
  ${If} $store_id == ""
    Return
  ${EndIf}
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4
  Push $5
  Push $6
  Push $7
  Push $8
  Push $9
  StrCpy $keys_left "0"
  !insertmacro DeleteCredentials "${CREDENTIALPREFIX}"
  !insertmacro DeleteCredentials "${OLDCREDENTIALPREFIX}"
  Pop $9
  Pop $8
  Pop $7
  Pop $6
  Pop $5
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
  ${If} $keys_left == "1"
    DetailPrint "Some API keys could not be removed from Credential Manager"
    MessageBox MB_OK|MB_ICONEXCLAMATION "$(keysLeft)" /SD IDOK
  ${EndIf}
FunctionEnd

Section Uninstall
  !insertmacro CheckIfAppIsRunning

  ; #1384: SteamVR may list this install among its applications and start it with itself. While
  ; SteamVR runs, the binary takes the install out of its list and turns the auto-launch off; it
  ; changes nothing otherwise, and never starts SteamVR. Either way the manifest and the binary go
  ; below, so SteamVR has nothing left to start. An update (/P) puts the manifest back and keeps
  ; the registration. Only a binary with the manifest beside it knows the argument: an older one
  ; would start the app instead. The time limit keeps a SteamVR that does not answer from holding
  ; the uninstall.
  ClearErrors
  ${GetOptions} $CMDLINE "/P" $R0
  ${If} ${Errors}
  ${AndIf} ${FileExists} "$INSTDIR\${STEAMVRMANIFEST}"
  ${AndIf} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
    nsExec::ExecToLog /TIMEOUT=20000 '"$INSTDIR\${MAINBINARYNAME}.exe" --steamvr-unregister'
    Pop $0
    ; 0 done, 1 SteamVR not running, 2 SteamVR refused, 3 no manifest (Unregistered in
    ; native/core/src/controller/steamvr.rs), or "timeout" / "error".
    DetailPrint "SteamVR application list: $0"
  ${EndIf}
  ClearErrors
  Delete "$INSTDIR\${STEAMVRMANIFEST}"

  ; Delete the app directory and its content from disk
  ; Copy main executable, under either name (ADR-014, 2.5): an install of another version's
  ; package (/VERSION) has it under the other one.
  Delete "$INSTDIR\${MAINBINARYNAME}.exe"
  Delete "$INSTDIR\${OTHERBINARYNAME}.exe"

  ; Delete resources
  {{#each resources}}
    Delete "$INSTDIR\\{{this.[1]}}"
  {{/each}}

  ; Delete external binaries
  {{#each binaries}}
    Delete "$INSTDIR\\{{this}}"
  {{/each}}

  ; ユーザーデータ (config.json / ログ / weights / downloaded_models) は既定では保持する。
  ; 別の保存先への更新後に既存 uninstaller を呼ぶ場合にも
  ; この Section が実行されるため、無条件削除すると全設定が失われる。
  ; 完全削除は「Delete AppData」チェックが入った場合のみ。
  ; config.json の隣に置くファイルは docs/spec/data-and-persistence.md の表を参照。
  ${If} $DeleteAppDataCheckboxState == 1
    ; The API keys first: secrets.json names them in the Credential Manager.
    Call un.DeleteStoredKeys
    ; The settings, with their lock, the copies set aside (unreadable files, the migrations up
    ; to 0.5) and a temporary file an interrupted save left: config.json.*.
    Delete "$INSTDIR\config.json"
    Delete "$INSTDIR\config.json.*"
    ; The id of the keys (and up to 0.5 the keys), the same way. While a key of this folder is
    ; still in Credential Manager, secrets.json stays: it holds the id that another uninstall
    ; with the app data needs to remove the rest (decided on #1011).
    ${If} $keys_left != "1"
      Delete "$INSTDIR\secrets.json"
    ${EndIf}
    Delete "$INSTDIR\secrets.json.*"
    Delete "$INSTDIR\voice_mute_state.json"
    Delete "$INSTDIR\.voice-mute-*"
    ; The lists of registered models, of the translation catalog's entries and of the speech
    ; recognition APIs the user added only: the model files stay where the user keeps them. A
    ; leading dot names a temporary file. The entries' keys went with the other API keys above.
    Delete "$INSTDIR\user_models.json"
    Delete "$INSTDIR\.user_models.json.*"
    Delete "$INSTDIR\translation_catalog.json"
    Delete "$INSTDIR\.translation_catalog.json.*"
    Delete "$INSTDIR\transcription_catalog.json"
    Delete "$INSTDIR\.transcription_catalog.json.*"
    Delete "$INSTDIR\telemetry_state.json"
    Delete "$INSTDIR\telemetry_state.json.*"
    RmDir /r "$INSTDIR\downloaded_models"
    RmDir /r "$INSTDIR\vc_runtimes"
    RmDir /r "$INSTDIR\logs"
    RmDir /r "$INSTDIR\weights"
    ; The copies of the saved phrases' audio the app made (#1746); the files the user chose stay
    ; where they are.
    RmDir /r "$INSTDIR\saved_phrases"
    ; Logs the Python backend up to 0.5 wrote next to the app.
    Delete "$INSTDIR\process.log"
    Delete "$INSTDIR\error.log"
    Delete "$INSTDIR\crash_trace.log"
    Delete "$INSTDIR\freeze_trace.log"
    Delete "$INSTDIR\startup_timing.log"
    ; The user's own files stay, and with them the install folder: translation-models\ holds
    ; model folders the user put there for versions before #597, and exports\ the vocabulary
    ; files the user exported.
    ${If} ${FileExists} "$INSTDIR\translation-models\*.*"
    ${OrIf} ${FileExists} "$INSTDIR\exports\*.*"
      DetailPrint "Kept your own files in translation-models and exports"
    ${EndIf}
  ${EndIf}

  ; インストーラが起動時 UI 言語受け渡し用に置くマーカーファイル。
  ; ユーザー設定ではなく一度きりの信号ファイルなので DeleteAppData の
  ; 有無に関わらず常に削除する (アプリを一度も起動せずアンインストール
  ; された場合、Python 側の消費・自己削除が走らず残るケアも兼ねる)。
  Delete "$INSTDIR\installer_language.txt"
  ; The same for the file a moved install leaves for the app (ADR-014, 2.5, 5).
  Delete "$INSTDIR\${MOVEDFROMFILE}"

  ; Delete update.exe
  Delete "$INSTDIR\update.exe"

  ; Remove abandoned update work files too.
  RmDir /r "$INSTDIR\.upd"

  ; The Python sidecar of an install from before 0.5.0 that was updated in place.
  Delete "$INSTDIR\${SIDECARBINARYNAME}.exe"

  ; Delete _internal folder (アプリ本体の一部なので常に削除)
  RmDir /r "$INSTDIR\_internal"

  ; Delete uninstaller
  Delete "$INSTDIR\uninstall.exe"

  {{#each resources_ancestors}}
  RMDir /REBOOTOK "$INSTDIR\\{{this}}"
  {{/each}}
  RMDir "$INSTDIR"

  !insertmacro DeleteAppUserModelId
  !insertmacro MUI_STARTMENU_GETFOLDER Application $AppStartMenuFolder
  !insertmacro UnpinShortcut "$SMPROGRAMS\$AppStartMenuFolder\${SHORTCUTNAME}.lnk"
  !insertmacro UnpinShortcut "$DESKTOP\${SHORTCUTNAME}.lnk"

  ; Remove start menu shortcut
  Delete "$SMPROGRAMS\$AppStartMenuFolder\${SHORTCUTNAME}.lnk"
  RMDir "$SMPROGRAMS\$AppStartMenuFolder"
  ; A passive install puts it at the top of the Start menu.
  Delete "$SMPROGRAMS\${SHORTCUTNAME}.lnk"

  ; Remove desktop shortcuts
  Delete "$DESKTOP\${SHORTCUTNAME}.lnk"

  ; Shortcuts under the names used up to 0.5.0, if an update did not replace them.
  !insertmacro UnpinShortcut "$SMPROGRAMS\${OLDSTARTMENUFOLDER}\${OLDSHORTCUTNAME}.lnk"
  !insertmacro UnpinShortcut "$SMPROGRAMS\${OLDSHORTCUTNAME}.lnk"
  !insertmacro UnpinShortcut "$DESKTOP\${OLDSHORTCUTNAME}.lnk"
  Delete "$SMPROGRAMS\${OLDSTARTMENUFOLDER}\${OLDSHORTCUTNAME}.lnk"
  RMDir "$SMPROGRAMS\${OLDSTARTMENUFOLDER}"
  Delete "$SMPROGRAMS\${OLDSHORTCUTNAME}.lnk"
  Delete "$DESKTOP\${OLDSHORTCUTNAME}.lnk"

  ; Remove registry information for add/remove programs
  !if "${INSTALLMODE}" == "both"
    DeleteRegKey SHCTX "${UNINSTKEY}"
  !else if "${INSTALLMODE}" == "perMachine"
    DeleteRegKey HKLM "${UNINSTKEY}"
  !else
    DeleteRegKey HKCU "${UNINSTKEY}"
  !endif
  ; ADR-014, 2.5: and the keys up to 0.6.x when they record this install, as an update that
  ; stopped half way may leave them.
  Call un.RemoveOldKeys

  DeleteRegValue HKCU "${MANUPRODUCTKEY}" "Installer Language"

  ; Delete app data
  ${If} $DeleteAppDataCheckboxState == 1
    SetShellVarContext current
    RmDir /r "$APPDATA\${BUNDLEID}"
    RmDir /r "$LOCALAPPDATA\${BUNDLEID}"
    RmDir /r "$APPDATA\${OLDBUNDLEID}"
    RmDir /r "$LOCALAPPDATA\${OLDBUNDLEID}"
  ${EndIf}

  ${GetOptions} $CMDLINE "/P" $R0
  IfErrors +2 0
    SetAutoClose true
SectionEnd

; ADR-014, 2.5, 1: where the install is, from the key this version writes, else from the one
; up to 0.6.x; and the Apps list entry to read with it.
Function ReadPreviousInstall
  Push $0
  ReadRegStr $PrevInstallLocation SHCTX "${MANUPRODUCTKEY}" ""
  ${If} $PrevInstallLocation == ""
    ReadRegStr $PrevInstallLocation SHCTX "${OLDMANUPRODUCTKEY}" ""
  ${EndIf}
  StrCpy $PrevUninstKey "${UNINSTKEY}"
  ReadRegStr $0 SHCTX "${UNINSTKEY}" "UninstallString"
  ${If} $0 == ""
    ReadRegStr $0 SHCTX "${OLDUNINSTKEY}" "UninstallString"
    ${IfThen} $0 != "" ${|} StrCpy $PrevUninstKey "${OLDUNINSTKEY}" ${|}
  ${EndIf}
  ClearErrors
  Pop $0
FunctionEnd

Function RestorePreviousInstallLocation
  ; MultiUser's "both" mode calls this again once it has chosen the mode, and so SHCTX.
  Call ReadPreviousInstall
  ${IfThen} $PrevInstallLocation != "" ${|} StrCpy $INSTDIR $PrevInstallLocation ${|}
  ; ADR-014, 2.5, 2: an install in the default folder up to 0.5.0 moves to the default folder of
  ; today, which the directory page shows; one in a folder the user chose stays. An install
  ; made by 0.5.1 or later is in the new default folder already: only its keys move.
  StrCpy $MoveFrom ""
  StrCpy $MoveTo "$LOCALAPPDATA\${PRODUCTNAME}"
  Push $0
  !insertmacro SameFolder "" "$INSTDIR" "$LOCALAPPDATA\${OLDINSTALLFOLDER}" $0
  ${If} $0 == "1"
    StrCpy $MoveFrom $INSTDIR
    StrCpy $INSTDIR $MoveTo
  ${EndIf}
  Pop $0
FunctionEnd

; ADR-014, 2.5, 2-5 and 9: the install in the default folder up to 0.5.0, updated in place in
; Section Install, moves to $MoveTo by renaming the folder on the same drive. Nothing is copied
; or deleted, and nothing (no link, no junction) is left at the old place: an older uninstaller
; that does not expect one could reach the data through it. When $MoveTo holds anything, or the
; rename fails (a file is open), the install stays where it is; the keys then record that place,
; and the next update tries again. $move_result says what happened.
Function MoveInstallFolder
  Push $0
  Push $1
  ; Never hold a working directory inside the folder being renamed.
  SetOutPath "$TEMP"
  ; An empty folder in its place is taken over; anything else there stays untouched.
  ${If} ${FileExists} "$MoveTo"
    RMDir "$MoveTo"
    ${If} ${FileExists} "$MoveTo"
      StrCpy $move_result "destination_not_empty"
      Goto move_done
    ${EndIf}
  ${EndIf}
  ; The app takes this file at its next start and rewrites the paths it saved under the old
  ; folder. Written before the rename, it travels with the files, so a run that stops right
  ; after the rename still hands it over. UTF-16 after a byte order mark: the folder's name may
  ; be outside the ANSI code page.
  ClearErrors
  FileOpen $0 "$INSTDIR\${MOVEDFROMFILE}" w
  IfErrors move_marker_failed
  FileWriteWord $0 65279
  FileWriteUTF16LE $0 "$INSTDIR"
  FileClose $0
  IfErrors move_marker_failed
  ; Processes that have just ended (WebView2's, the app's helpers) may still hold the folder.
  StrCpy $1 0
  move_retry:
    ClearErrors
    Rename "$INSTDIR" "$MoveTo"
    IfErrors 0 move_renamed
    IntOp $1 $1 + 1
    ${If} $1 < 10
      Sleep 500
      Goto move_retry
    ${EndIf}
    StrCpy $move_result "rename_failed"
    Delete "$INSTDIR\${MOVEDFROMFILE}"
    Goto move_done
  move_renamed:
    StrCpy $INSTDIR $MoveTo
    StrCpy $move_result "moved"
    Goto move_done
  move_marker_failed:
    StrCpy $move_result "marker_failed"
    Delete "$INSTDIR\${MOVEDFROMFILE}"
  move_done:
  ClearErrors
  Pop $1
  Pop $0
FunctionEnd

Function SkipIfPassive
  ${IfThen} $PassiveMode == 1  ${|} Abort ${|}
FunctionEnd

!macro SetLnkAppUserModelId shortcut
  !insertmacro ComHlpr_CreateInProcInstance ${CLSID_ShellLink} ${IID_IShellLink} r0 ""
  ${If} $0 P<> 0
    ${IUnknown::QueryInterface} $0 '("${IID_IPersistFile}",.r1)'
    ${If} $1 P<> 0
      ${IPersistFile::Load} $1 '("${shortcut}", ${STGM_READWRITE})'
      ${IUnknown::QueryInterface} $0 '("${IID_IPropertyStore}",.r2)'
      ${If} $2 P<> 0
        System::Call 'Oleaut32::SysAllocString(w "${BUNDLEID}") i.r3'
        System::Call '*${SYSSTRUCT_PROPERTYKEY}(${PKEY_AppUserModel_ID})p.r4'
        System::Call '*${SYSSTRUCT_PROPVARIANT}(${VT_BSTR},,&i4 $3)p.r5'
        ${IPropertyStore::SetValue} $2 '($4,$5)'

        System::Call 'Oleaut32::SysFreeString($3)'
        System::Free $4
        System::Free $5
        ${IPropertyStore::Commit} $2 ""
        ${IUnknown::Release} $2 ""
        ${IPersistFile::Save} $1 '("${shortcut}",1)'
      ${EndIf}
      ${IUnknown::Release} $1 ""
    ${EndIf}
    ${IUnknown::Release} $0 ""
  ${EndIf}
!macroend

Function CreateDesktopShortcut
  CreateShortcut "$DESKTOP\${SHORTCUTNAME}.lnk" "$INSTDIR\$main_binary.exe"
  !insertmacro SetLnkAppUserModelId "$DESKTOP\${SHORTCUTNAME}.lnk"
FunctionEnd

Function CreateStartMenuShortcut
  CreateDirectory "$SMPROGRAMS\$AppStartMenuFolder"
  CreateShortcut "$SMPROGRAMS\$AppStartMenuFolder\${SHORTCUTNAME}.lnk" "$INSTDIR\$main_binary.exe"
  !insertmacro SetLnkAppUserModelId "$SMPROGRAMS\$AppStartMenuFolder\${SHORTCUTNAME}.lnk"
FunctionEnd

; An install from 0.5.0 or earlier named its shortcuts after the binary (vrct-vox), in the
; Start menu folder VRCT-VOX or, from a passive install, at the top of the Start menu. Each
; one found is replaced by one under the display name in the same place, so an update keeps
; the shortcuts the user has, and only those, and the old names disappear.
!macro MigrateOldShortcut old new
  ; No UnpinShortcut here: the new shortcut has the same AppUserModelID (${BUNDLEID}).
  ${If} ${FileExists} "${old}"
    Delete "${old}"
    ${IfNot} ${FileExists} "${new}"
      CreateShortcut "${new}" "$INSTDIR\$main_binary.exe"
      !insertmacro SetLnkAppUserModelId "${new}"
    ${EndIf}
  ${EndIf}
!macroend

; ADR-014, 2.5, 7 and 8: once the install folder moved or the main binary took its new name, the
; shortcuts the installer made that are still there lead to the new place and name; one the user
; removed is not made again. Pinned items are not touched: a program cannot pin them again (the
; release notes ask to).
!macro RepointShortcut shortcut
  ${If} ${FileExists} "${shortcut}"
    CreateShortcut "${shortcut}" "$INSTDIR\$main_binary.exe"
    !insertmacro SetLnkAppUserModelId "${shortcut}"
  ${EndIf}
!macroend

Function RepointShortcuts
  !insertmacro RepointShortcut "$DESKTOP\${SHORTCUTNAME}.lnk"
  ; A passive install puts it at the top of the Start menu.
  !insertmacro RepointShortcut "$SMPROGRAMS\${SHORTCUTNAME}.lnk"
  ; The Start menu folder: the default one, and the one chosen on the wizard's page. (The
  ; shortcut there is made again further on in any case.)
  !insertmacro RepointShortcut "$SMPROGRAMS\${PRODUCTNAME}\${SHORTCUTNAME}.lnk"
  ${If} $AppStartMenuFolder != ""
    !insertmacro RepointShortcut "$SMPROGRAMS\$AppStartMenuFolder\${SHORTCUTNAME}.lnk"
  ${EndIf}
FunctionEnd

Function MigrateOldShortcuts
  !insertmacro MigrateOldShortcut "$DESKTOP\${OLDSHORTCUTNAME}.lnk" "$DESKTOP\${SHORTCUTNAME}.lnk"
  !insertmacro MigrateOldShortcut "$SMPROGRAMS\${OLDSHORTCUTNAME}.lnk" "$SMPROGRAMS\${SHORTCUTNAME}.lnk"
  ${If} ${FileExists} "$SMPROGRAMS\${OLDSTARTMENUFOLDER}\${OLDSHORTCUTNAME}.lnk"
    CreateDirectory "$SMPROGRAMS\${PRODUCTNAME}"
    !insertmacro MigrateOldShortcut "$SMPROGRAMS\${OLDSTARTMENUFOLDER}\${OLDSHORTCUTNAME}.lnk" "$SMPROGRAMS\${PRODUCTNAME}\${SHORTCUTNAME}.lnk"
    ; Only if empty: the folder may hold something the user put there.
    RMDir "$SMPROGRAMS\${OLDSTARTMENUFOLDER}"
  ${EndIf}
FunctionEnd
