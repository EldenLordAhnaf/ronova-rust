; Ronova installer (NSIS 3, Modern UI 2)
;
; Build:  makensis /DVERSION=1.4.0 installer.nsi     (VERSION must be numeric x.y.z)
; Expects dist\ronova.exe, dist\README.txt and dist\libmpv-2.dll.
;
; What it does: installs to Program Files, adds Start menu (+ optional desktop)
; shortcuts, registers "Open with Ronova" for audio/video files and lists Ronova
; under Settings > Default apps, adds an Apps & features entry, and upgrades
; cleanly over an older version.

Unicode true
ManifestDPIAware true
RequestExecutionLevel admin
SetCompressor /SOLID lzma

!define APPNAME "Ronova"
!define COMPANY "Ahnaf"
!define EXE "ronova.exe"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APPNAME}"
!define APP_KEY "Software\${APPNAME}"

!ifndef VERSION
  !define VERSION "1.4.0"
!endif

Name "${APPNAME}"
OutFile "Ronova-Setup-${VERSION}.exe"
InstallDir "$PROGRAMFILES64\${APPNAME}"
InstallDirRegKey HKLM "${APP_KEY}" "InstallDir"
BrandingText "${APPNAME} ${VERSION}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${APPNAME}"
VIAddVersionKey "CompanyName" "${COMPANY}"
VIAddVersionKey "FileDescription" "${APPNAME} installer"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "${COMPANY}"

!include "MUI2.nsh"
!include "FileFunc.nsh"

!define MUI_ICON "assets\icon.ico"
!define MUI_UNICON "assets\icon.ico"
!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TITLE "Welcome to ${APPNAME} ${VERSION}"
!define MUI_WELCOMEPAGE_TEXT "This will install ${APPNAME}, a local music and video player, on your computer.$\r$\n$\r$\nIt is safe to run this over an older version; your library and settings are kept.$\r$\n$\r$\nClick Next to continue."
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_TEXT "Launch ${APPNAME}"
!define MUI_FINISHPAGE_RUN_FUNCTION LaunchUnelevated

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; ---------------------------------------------------------------- helpers ---

; Launch as the normal user (the installer itself is elevated).
Function LaunchUnelevated
  Exec '"$WINDIR\explorer.exe" "$INSTDIR\${EXE}"'
FunctionEnd

!macro EnsureClosed
  check_executable:
    ; OPEN_EXISTING with GENERIC_WRITE probes the installed executable without
    ; creating or modifying it. Windows rejects write access to a running image.
    System::Call 'kernel32::CreateFileW(w "$INSTDIR\${EXE}", i 0x40000000, i 7, p 0, i 3, i 0x80, p 0) p .r0 ?e'
    Pop $1
    IntCmp $0 -1 executable_unavailable
    System::Call 'kernel32::CloseHandle(p r0)'
    Goto executable_ready
  executable_unavailable:
    ; ERROR_FILE_NOT_FOUND or ERROR_PATH_NOT_FOUND on a fresh install.
    StrCmp $1 2 executable_ready
    StrCmp $1 3 executable_ready
    DetailPrint "Cannot open the installed Ronova executable for writing (Windows error $1)."
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Cannot replace or remove Ronova (Windows error $1). If Ronova is open, choose Quit from the tray icon, then click Retry." /SD IDCANCEL IDRETRY check_executable
    SetErrorLevel 1
    Abort
  executable_ready:
!macroend

!macro Assoc EXT PROGID
  WriteRegStr HKLM "Software\Classes\.${EXT}\OpenWithProgids" "Ronova.${PROGID}" ""
  WriteRegStr HKLM "${APP_KEY}\Capabilities\FileAssociations" ".${EXT}" "Ronova.${PROGID}"
  WriteRegStr HKLM "Software\Classes\Applications\${EXE}\SupportedTypes" ".${EXT}" ""
!macroend

!macro Unassoc EXT PROGID
  DeleteRegValue HKLM "Software\Classes\.${EXT}\OpenWithProgids" "Ronova.${PROGID}"
!macroend

Function .onInit
  ; 64-bit registry view: this installer is a 32-bit exe, but Windows and Explorer
  ; read the 64-bit view, so Open-with / uninstall entries must be written there.
  SetRegView 64

  ; one installer at a time
  System::Call 'kernel32::CreateMutex(i 0, i 0, t "ronova-setup") i .r1 ?e'
  Pop $R0
  StrCmp $R0 0 +2
    Abort

FunctionEnd

Function un.onInit
  SetRegView 64
FunctionEnd

; --------------------------------------------------------------- sections ---

Section "Ronova (required)" SecMain
  SectionIn RO
  !insertmacro EnsureClosed
  SetOutPath "$INSTDIR"
  SetOverwrite on
  ClearErrors
  File "dist\${EXE}"
  IfErrors 0 +3
  SetErrorLevel 1
  Abort "Could not install the Ronova executable."
  File "assets\icon.ico"
  File "dist\libmpv-2.dll"
  File "dist\README.txt"

  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKLM "${APP_KEY}" "InstallDir" "$INSTDIR"
  WriteRegStr HKLM "${APP_KEY}" "Version" "${VERSION}"

  ; Apps & features
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayName" "${APPNAME}"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNINST_KEY}" "Publisher" "${COMPANY}"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\${EXE}"
  WriteRegStr HKLM "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKLM "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKLM "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINST_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKLM "${UNINST_KEY}" "EstimatedSize" "$0"

  ; Start menu
  CreateDirectory "$SMPROGRAMS\${APPNAME}"
  CreateShortCut "$SMPROGRAMS\${APPNAME}\${APPNAME}.lnk" "$INSTDIR\${EXE}" "" "$INSTDIR\${EXE}" 0
  CreateShortCut "$SMPROGRAMS\${APPNAME}\Uninstall ${APPNAME}.lnk" "$INSTDIR\uninstall.exe"
SectionEnd

Section "Desktop shortcut" SecDesktop
  CreateShortCut "$DESKTOP\${APPNAME}.lnk" "$INSTDIR\${EXE}" "" "$INSTDIR\${EXE}" 0
SectionEnd

Section "Open audio and video files with Ronova" SecAssoc
  ; ProgIds
  WriteRegStr HKLM "Software\Classes\Ronova.Audio" "" "Ronova Audio"
  WriteRegStr HKLM "Software\Classes\Ronova.Audio\shell\open" "MultiSelectModel" "Player"
  WriteRegStr HKLM "Software\Classes\Ronova.Audio\DefaultIcon" "" "$INSTDIR\icon.ico"
  WriteRegStr HKLM "Software\Classes\Ronova.Audio\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'
  WriteRegStr HKLM "Software\Classes\Ronova.Video" "" "Ronova Video"
  WriteRegStr HKLM "Software\Classes\Ronova.Video\shell\open" "MultiSelectModel" "Player"
  WriteRegStr HKLM "Software\Classes\Ronova.Video\DefaultIcon" "" "$INSTDIR\icon.ico"
  WriteRegStr HKLM "Software\Classes\Ronova.Video\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'

  ; Applications\ronova.exe: makes Ronova show up in "Open with"
  WriteRegStr HKLM "Software\Classes\Applications\${EXE}" "FriendlyAppName" "${APPNAME}"
  WriteRegStr HKLM "Software\Classes\Applications\${EXE}\shell\open" "MultiSelectModel" "Player"
  WriteRegStr HKLM "Software\Classes\Applications\${EXE}\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'

  ; Default apps (Settings > Apps > Default apps)
  WriteRegStr HKLM "${APP_KEY}\Capabilities" "ApplicationName" "${APPNAME}"
  WriteRegStr HKLM "${APP_KEY}\Capabilities" "ApplicationDescription" "Local music and video player"
  WriteRegStr HKLM "Software\RegisteredApplications" "${APPNAME}" "${APP_KEY}\Capabilities"

  !insertmacro Assoc "mp3" "Audio"
  !insertmacro Assoc "flac" "Audio"
  !insertmacro Assoc "m4a" "Audio"
  !insertmacro Assoc "aac" "Audio"
  !insertmacro Assoc "ogg" "Audio"
  !insertmacro Assoc "oga" "Audio"
  !insertmacro Assoc "opus" "Audio"
  !insertmacro Assoc "wav" "Audio"
  !insertmacro Assoc "mp4" "Video"
  !insertmacro Assoc "m4v" "Video"
  !insertmacro Assoc "mkv" "Video"
  !insertmacro Assoc "webm" "Video"
  !insertmacro Assoc "mov" "Video"

  ; tell Explorer the associations changed
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
SectionEnd

LangString DESC_Main ${LANG_ENGLISH} "The Ronova player and its files."
LangString DESC_Desktop ${LANG_ENGLISH} "Add a Ronova shortcut to your desktop."
LangString DESC_Assoc ${LANG_ENGLISH} "Add Ronova to the Open with list and Default apps for audio and video files. Your current defaults are not changed."
!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecMain} $(DESC_Main)
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} $(DESC_Desktop)
  !insertmacro MUI_DESCRIPTION_TEXT ${SecAssoc} $(DESC_Assoc)
!insertmacro MUI_FUNCTION_DESCRIPTION_END

; -------------------------------------------------------------- uninstall ---

Section "Uninstall"
  !insertmacro EnsureClosed
  ClearErrors
  Delete "$INSTDIR\${EXE}"
  IfErrors 0 +3
  SetErrorLevel 1
  Abort "Could not remove the Ronova executable."
  Delete "$INSTDIR\icon.ico"
  Delete "$INSTDIR\libmpv-2.dll"
  Delete "$INSTDIR\README.txt"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\${APPNAME}\${APPNAME}.lnk"
  Delete "$SMPROGRAMS\${APPNAME}\Uninstall ${APPNAME}.lnk"
  RMDir "$SMPROGRAMS\${APPNAME}"
  Delete "$DESKTOP\${APPNAME}.lnk"

  !insertmacro Unassoc "mp3" "Audio"
  !insertmacro Unassoc "flac" "Audio"
  !insertmacro Unassoc "m4a" "Audio"
  !insertmacro Unassoc "aac" "Audio"
  !insertmacro Unassoc "ogg" "Audio"
  !insertmacro Unassoc "oga" "Audio"
  !insertmacro Unassoc "opus" "Audio"
  !insertmacro Unassoc "wav" "Audio"
  !insertmacro Unassoc "mp4" "Video"
  !insertmacro Unassoc "m4v" "Video"
  !insertmacro Unassoc "mkv" "Video"
  !insertmacro Unassoc "webm" "Video"
  !insertmacro Unassoc "mov" "Video"
  DeleteRegKey HKLM "Software\Classes\Ronova.Audio"
  DeleteRegKey HKLM "Software\Classes\Ronova.Video"
  DeleteRegKey HKLM "Software\Classes\Applications\${EXE}"
  DeleteRegValue HKLM "Software\RegisteredApplications" "${APPNAME}"
  DeleteRegKey HKLM "${APP_KEY}"
  DeleteRegKey HKLM "${UNINST_KEY}"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'

  ; library + settings live in the user's AppData; keep them unless asked
  SetShellVarContext current
  IfFileExists "$APPDATA\ronova\*.*" 0 done
  MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Also delete your Ronova library and settings?$\r$\n$\r$\n(Your music and video files are never touched.)" /SD IDNO IDNO done
  RMDir /r "$APPDATA\ronova"
  done:
SectionEnd
