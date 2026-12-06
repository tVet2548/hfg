!include "MUI2.nsh"

Name "LiteDroid"
OutFile "..\dist-installer\LiteDroid_Setup_NSIS.exe"
InstallDir "$LOCALAPPDATA\Programs\LiteDroid"
InstallDirRegKey HKCU "Software\LiteDroid" "InstallDir"
RequestExecutionLevel user

!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

Section "LiteDroid Core" SecCore
  SetOutPath "$INSTDIR"
  File "..\target\release\LiteDroidManager.exe"
  File "..\target\release\LiteDroidPlayer.exe"

  SetOutPath "$INSTDIR\config"
  File "..\config\packages.json"

  SetOutPath "$INSTDIR\assets\wallpapers"
  File "..\assets\wallpapers\pixel_2_xl.jpg"
  File "..\assets\wallpapers\pixel_8.jpg"

  WriteRegStr HKCU "Software\LiteDroid" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\LiteDroid" "DisplayName" "LiteDroid Android Emulator"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\LiteDroid" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\LiteDroid" "DisplayIcon" "$INSTDIR\LiteDroidManager.exe"
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  CreateDirectory "$SMPROGRAMS\LiteDroid"
  CreateShortCut "$SMPROGRAMS\LiteDroid\LiteDroid.lnk" "$INSTDIR\LiteDroidManager.exe"
  CreateShortCut "$SMPROGRAMS\LiteDroid\Uninstall.lnk" "$INSTDIR\Uninstall.exe"
  CreateShortCut "$DESKTOP\LiteDroid.lnk" "$INSTDIR\LiteDroidManager.exe"
SectionEnd

Section "Uninstall"
  Delete "$DESKTOP\LiteDroid.lnk"
  RMDir /r "$SMPROGRAMS\LiteDroid"
  Delete "$INSTDIR\LiteDroidManager.exe"
  Delete "$INSTDIR\LiteDroidPlayer.exe"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir /r "$INSTDIR\config"
  RMDir /r "$INSTDIR\assets"
  RMDir "$INSTDIR"

  MessageBox MB_YESNO|MB_ICONQUESTION "Delete Android instances, downloaded SDKs, and game data in $LOCALAPPDATA\LiteDroid?" IDNO skip_wipe
    RMDir /r "$LOCALAPPDATA\LiteDroid"
  skip_wipe:

  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\LiteDroid"
  DeleteRegKey HKCU "Software\LiteDroid"
SectionEnd
