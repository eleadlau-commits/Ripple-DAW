; Ripple Workspace's Windows installer (RippleWorkspaceSetup.exe), built with NSIS
; (zlib/libpng licence; the bzip2 compressor below is under the bzip2 licence, so nothing in the
; installer is GPL or CPL). scripts/build-installer.sh builds it from the release's
; ripple-workspace-windows folder; makensis runs on Linux and Windows alike.
;
;   makensis -DAPP_DIR=<folder with ripple-workspace.exe and web\> -DVERSION=<build number>
;            -DWEBVIEW2=<MicrosoftEdgeWebview2Setup.exe> -DOUT=<setup .exe> installer/ripple-workspace.nsi
;
; Per user, no administrator: the app goes to %LOCALAPPDATA%\Programs\Ripple Workspace, its
; Start menu shortcut and (if ticked) desktop shortcut to this user's, the uninstaller to this
; user's list in Settings > Apps, and .ripple files open in the app. WebView2 is installed with
; Microsoft's bootstrapper when it is missing (Windows 11 has it). The native UI's preview
; (ripple-workspace-native.exe, when the folder has it) gets a second Start menu shortcut; .ripple
; files stay with the app.

Unicode true
SetCompressor /SOLID bzip2
RequestExecutionLevel user
ManifestDPIAware true

!ifndef APP_DIR
  !error "-DAPP_DIR=<the app's folder> is needed"
!endif
!ifndef WEBVIEW2
  !error "-DWEBVIEW2=<MicrosoftEdgeWebview2Setup.exe> is needed"
!endif
!ifndef VERSION
  !define VERSION "0"
!endif
!ifndef OUT
  !define OUT "RippleWorkspaceSetup.exe"
!endif

!define NAME "Ripple Workspace"
!define EXE "ripple-workspace.exe"
!define NATIVE_EXE "ripple-workspace-native.exe"
!define NATIVE_NAME "${NAME} (new native UI, preview)"
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\RippleWorkspace"
!define PROGID "RippleWorkspace.Song"
!define ICON "${__FILEDIR__}\..\app\web\brand\ripple-workspace.ico"
; WebView2 Runtime's client id (Microsoft's documented key for checking it is installed).
!define WV2 "Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"

Name "${NAME}"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\${NAME}"
BrandingText "${NAME} build ${VERSION}"

VIProductVersion "0.1.0.${VERSION}"
VIAddVersionKey "ProductName" "${NAME}"
VIAddVersionKey "FileDescription" "${NAME} setup"
VIAddVersionKey "ProductVersion" "build ${VERSION}"
VIAddVersionKey "FileVersion" "0.1.0.${VERSION}"
VIAddVersionKey "LegalCopyright" "Ripple"

!include "MUI2.nsh"
!include "LogicLib.nsh"

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_ABORTWARNING
!define MUI_COMPONENTSPAGE_NODESC
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Open ${NAME}"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; SHChangeNotify(SHCNE_ASSOCCHANGED): Explorer picks up the .ripple icon and Open at once.
!macro AssocChanged
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend

Function .onInit
  SetShellVarContext current
FunctionEnd

Function un.onInit
  SetShellVarContext current
FunctionEnd

Section "${NAME}" SecApp
  SectionIn RO
  SetOutPath "$INSTDIR"
  ; A running copy holds its exe: ask to close it rather than fail halfway.
  retry:
  ClearErrors
  ${If} ${FileExists} "$INSTDIR\${EXE}"
    Delete "$INSTDIR\${EXE}"
    ${If} ${Errors}
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "${NAME} is running. Close it, then press Retry." /SD IDCANCEL IDRETRY retry
      Abort
    ${EndIf}
  ${EndIf}
  ${If} ${FileExists} "$INSTDIR\${NATIVE_EXE}"
    Delete "$INSTDIR\${NATIVE_EXE}"
    ${If} ${Errors}
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "${NATIVE_NAME} is running. Close it, then press Retry." /SD IDCANCEL IDRETRY retry
      Abort
    ${EndIf}
  ${EndIf}
  ; The page is replaced whole, so no file of an older build stays behind.
  RMDir /r "$INSTDIR\web"
  File /r "${APP_DIR}\*.*"
  File "/oname=$INSTDIR\ripple-workspace.ico" "${ICON}"

  ; WebView2: Windows 11 has it; elsewhere Microsoft's bootstrapper installs it for this user.
  ReadRegStr $0 HKLM "${WV2}" "pv"
  ${If} $0 == ""
  ${OrIf} $0 == "0.0.0.0"
    ReadRegStr $0 HKCU "${WV2}" "pv"
  ${EndIf}
  ${If} $0 == ""
  ${OrIf} $0 == "0.0.0.0"
    DetailPrint "Installing Microsoft Edge WebView2 Runtime..."
    InitPluginsDir
    SetOutPath "$PLUGINSDIR"
    File "/oname=$PLUGINSDIR\MicrosoftEdgeWebview2Setup.exe" "${WEBVIEW2}"
    ExecWait '"$PLUGINSDIR\MicrosoftEdgeWebview2Setup.exe" /silent /install' $1
    ${If} $1 != 0
      MessageBox MB_OK|MB_ICONEXCLAMATION "WebView2 didn't install (code $1). ${NAME} needs it: install it from https://developer.microsoft.com/microsoft-edge/webview2/" /SD IDOK
    ${EndIf}
    SetOutPath "$INSTDIR"
  ${EndIf}

  ; The Start menu.
  CreateShortcut "$SMPROGRAMS\${NAME}.lnk" "$INSTDIR\${EXE}" "" "$INSTDIR\${EXE}" 0
  ; The native UI's preview, beside it (its exe carries the same icon).
  !if /FileExists "${APP_DIR}\${NATIVE_EXE}"
    CreateShortcut "$SMPROGRAMS\${NATIVE_NAME}.lnk" "$INSTDIR\${NATIVE_EXE}" "" "$INSTDIR\${NATIVE_EXE}" 0
  !endif

  ; .ripple files open in the app ("ripple-workspace.exe" "<the file>").
  WriteRegStr HKCU "Software\Classes\.ripple" "" "${PROGID}"
  WriteRegStr HKCU "Software\Classes\.ripple\OpenWithProgids" "${PROGID}" ""
  WriteRegStr HKCU "Software\Classes\${PROGID}" "" "${NAME} song"
  WriteRegStr HKCU "Software\Classes\${PROGID}\DefaultIcon" "" "$INSTDIR\${EXE},0"
  WriteRegStr HKCU "Software\Classes\${PROGID}\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'
  WriteRegStr HKCU "Software\Classes\Applications\${EXE}\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'
  WriteRegStr HKCU "Software\Classes\Applications\${EXE}\SupportedTypes" ".ripple" ""
  !insertmacro AssocChanged

  ; Settings > Apps (this user's).
  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKCU "${KEY}" "DisplayName" "${NAME}"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "build ${VERSION}"
  WriteRegStr HKCU "${KEY}" "Publisher" "Ripple"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\${EXE},0"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegStr HKCU "${KEY}" "URLInfoAbout" "https://github.com/eleadlau-commits/Ripple-DAW"
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
SectionEnd

Section /o "Desktop shortcut" SecDesktop
  CreateShortcut "$DESKTOP\${NAME}.lnk" "$INSTDIR\${EXE}" "" "$INSTDIR\${EXE}" 0
SectionEnd

Section "Uninstall"
  Delete "$SMPROGRAMS\${NAME}.lnk"
  Delete "$SMPROGRAMS\${NATIVE_NAME}.lnk"
  Delete "$DESKTOP\${NAME}.lnk"

  ; Only what the installer put there (never a folder the user chose: the folder is fixed).
  RMDir /r "$INSTDIR\web"
  Delete "$INSTDIR\ripple-workspace.exe"
  Delete "$INSTDIR\${NATIVE_EXE}"
  Delete "$INSTDIR\ripple-stems.exe"
  Delete "$INSTDIR\onnxruntime*.*"
  Delete "$INSTDIR\ripple-workspace.ico"
  Delete "$INSTDIR\uninstall.exe"
  ; The page's own storage (WebView2's profile: autosaves, layouts) stays unless asked. Songs
  ; saved to files (Documents\Ripple Workspace) are never touched.
  ${If} ${FileExists} "$INSTDIR\${EXE}.WebView2\*.*"
    MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Also remove ${NAME}'s autosaves and window settings on this computer? Songs you saved to files are kept either way." /SD IDNO IDNO keep
    RMDir /r "$INSTDIR\${EXE}.WebView2"
    keep:
  ${EndIf}
  RMDir "$INSTDIR"

  ; .ripple files: unlinked only if they still point here.
  ReadRegStr $0 HKCU "Software\Classes\.ripple" ""
  ${If} $0 == "${PROGID}"
    DeleteRegValue HKCU "Software\Classes\.ripple" ""
  ${EndIf}
  DeleteRegValue HKCU "Software\Classes\.ripple\OpenWithProgids" "${PROGID}"
  DeleteRegKey /ifempty HKCU "Software\Classes\.ripple\OpenWithProgids"
  DeleteRegKey /ifempty HKCU "Software\Classes\.ripple"
  DeleteRegKey HKCU "Software\Classes\${PROGID}"
  DeleteRegKey HKCU "Software\Classes\Applications\${EXE}"
  !insertmacro AssocChanged

  DeleteRegKey HKCU "${KEY}"
SectionEnd
