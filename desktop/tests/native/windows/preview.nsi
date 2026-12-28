Unicode true
!include "MUI2.nsh"
!include "FileFunc.nsh"
!define MUI_ICON "icon.ico"
!define MUI_UNICON "icon.ico"
; Windows and WinGet read the version from the list of installed apps.
!ifndef VERSION
  !error "Pass the version, such as makensis -DVERSION=1.0.0"
!endif
!define APP_ID "com.richlylabs.nutriterm.local"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_ID}"
Name "Nutriterm"
OutFile "Nutriterm-Setup-x64.exe"
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\Nutriterm"
InstallDirRegKey HKCU "${UNINSTALL_KEY}" "InstallLocation"
BrandingText " "
ShowInstDetails show
ShowUninstDetails show

; /UPDATE comes from the app after its own Download and install. It skips the
; questions, and /REOPEN starts the new version.
Var Update

!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipInUpdate
!insertmacro MUI_PAGE_WELCOME
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipInUpdate
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipInUpdate
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/UPDATE" $1
  IfErrors done
  StrCpy $Update "yes"
  SetAutoClose true
  done:
FunctionEnd

Function SkipInUpdate
  StrCmp $Update "yes" 0 show
  Abort
  show:
FunctionEnd

Function .onInstSuccess
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/REOPEN" $1
  IfErrors done
  Exec '"$INSTDIR\nutriterm-desktop.exe"'
  done:
FunctionEnd

Section
  ; Refuse to overwrite unrelated files in a nonempty destination.
  IfFileExists "$INSTDIR\*.*" 0 install
  IfFileExists "$INSTDIR\NutritermLocal.ini" 0 occupied
  ReadINIStr $0 "$INSTDIR\NutritermLocal.ini" "app" "id"
  StrCmp $0 "${APP_ID}" install occupied
  occupied:
    MessageBox MB_OK|MB_ICONSTOP "Choose an empty directory or an existing Nutriterm installation." /SD IDOK
    SetErrorLevel 2
    Abort
  install:
    IfFileExists "$INSTDIR\nutriterm-desktop.exe" 0 closed
    StrCpy $1 0
  wait:
    ; Windows refuses to write to a program that is running.
    ClearErrors
    FileOpen $0 "$INSTDIR\nutriterm-desktop.exe" a
    IfErrors 0 free
    ; The app closes itself for an update. Give it 30 seconds to save.
    StrCmp $Update "yes" 0 open
    IntOp $1 $1 + 1
    Sleep 250
    IntCmp $1 120 open wait open
  open:
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Close every Nutriterm window, then choose Retry." /SD IDCANCEL IDRETRY wait
    SetErrorLevel 32
    Abort
  free:
    FileClose $0
  closed:
    SetOutPath "$INSTDIR"
    File "nutriterm-desktop.exe"
    File "WebView2Loader.dll"
    File /r "licenses"
    WriteINIStr "$INSTDIR\NutritermLocal.ini" "app" "id" "${APP_ID}"
    WriteUninstaller "$INSTDIR\Uninstall.exe"
    ; Only our own tests pass this. It keeps their copies out of the Start menu
    ; and the list of installed apps.
    ${GetParameters} $0
    ClearErrors
    ${GetOptions} $0 "/UNREGISTERED" $1
    IfErrors 0 complete
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "Nutriterm"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "Richly Labs Inc."
    WriteRegStr HKCU "${UNINSTALL_KEY}" "URLInfoAbout" "https://nutriterm.com"
    ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
    WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" "$0"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" '"$INSTDIR\nutriterm-desktop.exe"'
    WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
    WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
    WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
    WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
    StrCpy $0 "$SMPROGRAMS\Nutriterm.lnk"
    IfFileExists "$0" complete
    ClearErrors
    CreateShortcut "$0" "$INSTDIR\nutriterm-desktop.exe"
    IfErrors complete
    WriteINIStr "$INSTDIR\NutritermLocal.ini" "app" "mainShortcut" "yes"
    ReadINIStr $0 "$INSTDIR\NutritermLocal.ini" "app" "shortcut"
    StrCmp $0 "yes" 0 complete
    Delete "$SMPROGRAMS\Nutriterm Local.lnk"
    DeleteINIStr "$INSTDIR\NutritermLocal.ini" "app" "shortcut"
  complete:
SectionEnd

Section "Uninstall"
  ReadINIStr $0 "$INSTDIR\NutritermLocal.ini" "app" "id"
  StrCmp $0 "${APP_ID}" remove
  SetErrorLevel 2
  Abort
  remove:
  ; A running app locks the executable. Keep the installer marker,
  ; shortcuts and uninstaller until all packaged files can be removed.
  ClearErrors
  Delete "$INSTDIR\nutriterm-desktop.exe"
  IfErrors locked
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\licenses\LICENSE"
  Delete "$INSTDIR\licenses\LICENSE-APACHE"
  Delete "$INSTDIR\licenses\RENDERER-LICENSES.txt"
  Delete "$INSTDIR\licenses\THIRD_PARTY_LICENSES.txt"
  Delete "$INSTDIR\licenses\RUST-COPYRIGHT.html"
  Delete "$INSTDIR\licenses\LICENSING.md"
  Delete "$INSTDIR\licenses\BUILDING.md"
  Delete "$INSTDIR\licenses\CONTRIBUTING.md"
  Delete "$INSTDIR\licenses\NOTICE"
  Delete "$INSTDIR\licenses\CREDITS.md"
  Delete "$INSTDIR\licenses\THIRD_PARTY_NOTICES.md"
  Delete "$INSTDIR\licenses\OFL-Inter.txt"
  Delete "$INSTDIR\licenses\OFL-JetBrainsMono.txt"
  Delete "$INSTDIR\licenses\OFL-VT323.txt"
  IfErrors locked
  RMDir "$INSTDIR\licenses"
  ReadINIStr $0 "$INSTDIR\NutritermLocal.ini" "app" "mainShortcut"
  StrCmp $0 "yes" 0 legacy
  Delete "$SMPROGRAMS\Nutriterm.lnk"
  legacy:
  ReadINIStr $0 "$INSTDIR\NutritermLocal.ini" "app" "shortcut"
  StrCmp $0 "yes" 0 unregister
  Delete "$SMPROGRAMS\Nutriterm Local.lnk"
  unregister:
  ReadRegStr $0 HKCU "${UNINSTALL_KEY}" "InstallLocation"
  StrCmp $0 "$INSTDIR" 0 finish
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  finish:
  Delete "$INSTDIR\NutritermLocal.ini"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Goto done
  locked:
    MessageBox MB_OK|MB_ICONSTOP "Close Nutriterm and try uninstalling again." /SD IDOK
    SetErrorLevel 32
    Abort
  done:
SectionEnd
