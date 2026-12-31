; Per-user installer, no administrator rights. Compiled by build.sh, which defines
; VERSION, EXE, ICON and OUT.
Unicode true
!include MUI2.nsh
!include LogicLib.nsh
!include x64.nsh
!include WinVer.nsh
!include FileFunc.nsh

!define UNINST "Software\Microsoft\Windows\CurrentVersion\Uninstall\ScaleApp"
!define RUN "Software\Microsoft\Windows\CurrentVersion\Run"

Name "Scale"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Scale"
InstallDirRegKey HKCU "${UNINST}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ManifestDPIAware true
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Scale"
VIAddVersionKey "FileDescription" "Scale installer"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" ""

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_ABORTWARNING
!define MUI_COMPONENTSPAGE_SMALLDESC
!define MUI_FINISHPAGE_RUN "$INSTDIR\Scale.exe"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; Asks a running copy to stop, using the Scale.exe in ${FROM}.
!macro CloseRunning FROM
  ${Do}
    ExecWait '"${FROM}\Scale.exe" --quit' $0
    ${If} $0 == 0
      ${ExitDo}
    ${EndIf}
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Scale is still running.$\r$\n$\r$\nRight-click its icon next to the clock, choose Quit, then press Retry." /SD IDCANCEL IDRETRY +2
    Abort "Scale is still running."
  ${Loop}
!macroend

Section "Scale" SecApp
  SectionIn RO
  InitPluginsDir
  SetOutPath "$PLUGINSDIR"
  File "/oname=Scale.exe" "${EXE}"
  !insertmacro CloseRunning "$PLUGINSDIR"
  SetOutPath "$INSTDIR"
  ClearErrors
  File "/oname=Scale.exe" "${EXE}"
  ${If} ${Errors}
    Abort "Could not write to $INSTDIR."
  ${EndIf}
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Scale.lnk" "$INSTDIR\Scale.exe"
  WriteRegStr HKCU "${UNINST}" "DisplayName" "Scale"
  WriteRegStr HKCU "${UNINST}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST}" "DisplayIcon" "$INSTDIR\Scale.exe"
  WriteRegStr HKCU "${UNINST}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINST}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINST}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINST}" "EstimatedSize" "$0"
SectionEnd

Section "Desktop shortcut" SecDesktop
  CreateShortcut "$DESKTOP\Scale.lnk" "$INSTDIR\Scale.exe"
SectionEnd

Section /o "Start with Windows, in the tray" SecStart
  WriteRegStr HKCU "${RUN}" "ScaleApp" '"$INSTDIR\Scale.exe" --hidden'
SectionEnd

; Unticking it when reinstalling turns it off again.
Section "-Tidy"
  ${IfNot} ${SectionIsSelected} ${SecStart}
    DeleteRegValue HKCU "${RUN}" "ScaleApp"
  ${EndIf}
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecApp} "The app itself, with a Start menu shortcut."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "Puts a shortcut on the desktop."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecStart} "Listens for weigh-ins from the moment you sign in."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Function .onInit
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastWin10}
    MessageBox MB_ICONSTOP "Scale needs 64-bit Windows 10 or later." /SD IDOK
    Abort
  ${EndIf}
  ; Reinstalling: start from what was chosen last time.
  ReadRegStr $0 HKCU "${UNINST}" "InstallLocation"
  ${If} $0 != ""
    ReadRegStr $1 HKCU "${RUN}" "ScaleApp"
    ${If} $1 != ""
      !insertmacro SelectSection ${SecStart}
    ${EndIf}
    ${IfNot} ${FileExists} "$DESKTOP\Scale.lnk"
      !insertmacro UnselectSection ${SecDesktop}
    ${EndIf}
  ${EndIf}
FunctionEnd

Section "Uninstall"
  !insertmacro CloseRunning "$INSTDIR"
  Delete "$INSTDIR\Scale.exe"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Scale.lnk"
  Delete "$DESKTOP\Scale.lnk"
  DeleteRegValue HKCU "${RUN}" "ScaleApp"
  DeleteRegKey HKCU "${UNINST}"
  DeleteRegKey HKCU "Software\Classes\AppUserModelId\ScaleApp"
  Delete "$LOCALAPPDATA\ScaleApp\icon.png"
  ; Named files only, and never without asking.
  ${If} ${FileExists} "$LOCALAPPDATA\ScaleApp\readings.db"
    MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Also delete your saved weigh-ins?$\r$\n$\r$\nThis can't be undone. Choose No to keep them for next time." /SD IDNO IDNO keep
    Delete "$LOCALAPPDATA\ScaleApp\readings.db"
    Delete "$LOCALAPPDATA\ScaleApp\scale-app.log"
    RMDir "$LOCALAPPDATA\ScaleApp"
    keep:
  ${EndIf}
SectionEnd
