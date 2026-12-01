; Ronova installer (NSIS) — registers file associations so Ronova appears in
; Windows' "Open with" list for audio and video files.

!define APPNAME "Ronova"
!define COMPANY "Ahnaf"
!define EXE "ronova.exe"

!ifndef VERSION
  !define VERSION "1.0.0"
!endif

Name "${APPNAME} ${VERSION}"
OutFile "Ronova-Setup-${VERSION}.exe"
InstallDir "$PROGRAMFILES64\${APPNAME}"
RequestExecutionLevel admin
SetCompressor /SOLID lzma

!define MUI_ABORTWARNING
!include "MUI2.nsh"
!define MUI_ICON "assets\icon.ico"
!define MUI_UNICON "assets\icon.ico"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  ; one instance of the installer at a time
  System::Call 'kernel32::CreateMutexA(i 0, i 0, t "ronova-setup") i .r1 ?e'
  Pop $R0
  StrCmp $R0 0 +2
    Abort
FunctionEnd

Section "Install"
  SetOutPath "$INSTDIR"
  File "dist\${EXE}"
  File "assets\icon.ico"
  File /nonfatal "dist\libmpv-2.dll"
  File "dist\README.txt"

  ; Start menu shortcut
  CreateDirectory "$SMPROGRAMS\${APPNAME}"
  CreateShortCut "$SMPROGRAMS\${APPNAME}\${APPNAME}.lnk" "$INSTDIR\${EXE}" "" "$INSTDIR\${EXE}"
  CreateShortCut "$DESKTOP\${APPNAME}.lnk" "$INSTDIR\${EXE}" "" "$INSTDIR\${EXE}"

  ; ProgIds
  WriteRegStr HKLM "Software\Classes\Ronova.Audio" "" "Ronova Audio"
  WriteRegStr HKLM "Software\Classes\Ronova.Audio\DefaultIcon" "" "$INSTDIR\icon.ico"
  WriteRegStr HKLM "Software\Classes\Ronova.Audio\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'
  WriteRegStr HKLM "Software\Classes\Ronova.Video" "" "Ronova Video"
  WriteRegStr HKLM "Software\Classes\Ronova.Video\DefaultIcon" "" "$INSTDIR\icon.ico"
  WriteRegStr HKLM "Software\Classes\Ronova.Video\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'
  WriteRegStr HKLM "Software\Classes\Applications\ronova.exe\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'

  ; "Open with Ronova" for every supported extension
  !macro AssociateExt EXT PROGID
    WriteRegStr HKLM "Software\Classes\.${EXT}\OpenWithProgids" "Ronova.${PROGID}" ""
  !macroend
  !insertmacro AssociateExt "mp3" "Audio"
  !insertmacro AssociateExt "flac" "Audio"
  !insertmacro AssociateExt "m4a" "Audio"
  !insertmacro AssociateExt "aac" "Audio"
  !insertmacro AssociateExt "ogg" "Audio"
  !insertmacro AssociateExt "oga" "Audio"
  !insertmacro AssociateExt "opus" "Audio"
  !insertmacro AssociateExt "wav" "Audio"
  !insertmacro AssociateExt "mp4" "Video"
  !insertmacro AssociateExt "m4v" "Video"
  !insertmacro AssociateExt "mkv" "Video"
  !insertmacro AssociateExt "webm" "Video"
  !insertmacro AssociateExt "mov" "Video"

  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Ronova" "DisplayName" "${APPNAME}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Ronova" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Ronova" "Publisher" "${COMPANY}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Ronova" "DisplayIcon" "$INSTDIR\${EXE}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Ronova" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteUninstaller "$INSTDIR\uninstall.exe"
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\libmpv-2.dll"
  Delete "$INSTDIR\icon.ico"
  Delete "$INSTDIR\README.txt"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${APPNAME}\${APPNAME}.lnk"
  RMDir "$SMPROGRAMS\${APPNAME}"
  Delete "$DESKTOP\${APPNAME}.lnk"
  DeleteRegKey HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Ronova"
  DeleteRegKey HKLM "Software\Classes\Ronova.Audio"
  DeleteRegKey HKLM "Software\Classes\Ronova.Video"
SectionEnd
