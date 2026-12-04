Unicode true
Name "Webtoon Viewer"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Webtoon Viewer"
InstallDirRegKey HKCU "Software\Webtoon Viewer" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ShowInstDetails show
ShowUninstDetails show

!define MUI_ICON "${PAYLOAD}\bitpath.ico"
!define MUI_UNICON "${MUI_ICON}"
!include "MUI2.nsh"
!include "x64.nsh"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "Webtoon Viewer requires Windows x64."
    Abort
  ${EndIf}
FunctionEnd

Section "Webtoon Viewer"
  SetOutPath "$INSTDIR"
  File "${PAYLOAD}\webtoon-viewer.exe"
  File "${PAYLOAD}\libopenslide-1.dll"
  SetOutPath "$INSTDIR\Licenses"
  File /r "${PAYLOAD}\Licenses\*"
  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "Software\Webtoon Viewer" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\WebtoonViewer" "DisplayName" "Webtoon Viewer"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\WebtoonViewer" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\WebtoonViewer" "DisplayIcon" "$INSTDIR\webtoon-viewer.exe,0"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\WebtoonViewer" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  CreateDirectory "$SMPROGRAMS\Webtoon Viewer"
  CreateShortcut "$SMPROGRAMS\Webtoon Viewer\Webtoon Viewer.lnk" "$INSTDIR\webtoon-viewer.exe"
  CreateShortcut "$SMPROGRAMS\Webtoon Viewer\Uninstall.lnk" "$INSTDIR\Uninstall.exe"
SectionEnd

Section "Uninstall"
  Delete "$SMPROGRAMS\Webtoon Viewer\Webtoon Viewer.lnk"
  Delete "$SMPROGRAMS\Webtoon Viewer\Uninstall.lnk"
  RMDir "$SMPROGRAMS\Webtoon Viewer"
  Delete "$INSTDIR\webtoon-viewer.exe"
  Delete "$INSTDIR\libopenslide-1.dll"
  RMDir /r "$INSTDIR\Licenses"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "Software\Webtoon Viewer"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\WebtoonViewer"
SectionEnd
