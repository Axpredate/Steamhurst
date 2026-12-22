; Windows installer for Steamhurst (built with NSIS on Linux in the release workflow).
; Usage: makensis -DVERSION=0.1.2 packaging/windows/installer.nsi (from the repo root).
; NSIS resolves relative paths from this script folder, so dist is ../../dist.

Unicode True
!ifndef VERSION
!define VERSION "dev"
!endif

Name "Steamhurst ${VERSION}"
Caption "Install Steamhurst ${VERSION}"
OutFile "../../dist/steamhurst-windows-x64-setup.exe"
InstallDir "$PROGRAMFILES64\Steamhurst"
InstallDirRegKey HKLM "Software\Steamhurst" "Install_Dir"
RequestExecutionLevel admin
ShowInstDetails show
ShowUninstDetails show

Page directory
Page components
Page instfiles

UninstPage uninstConfirm
UninstPage instfiles

Section "Steamhurst (required)" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"
  File "../../dist/steamhurst-windows-x64/steamhurst.exe"
  File "../../dist/steamhurst-windows-x64/README.md"
  File "../../dist/steamhurst-windows-x64/LICENSE"
  File "../../dist/steamhurst-windows-x64/SECURITY.md"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  WriteRegStr HKLM "Software\Steamhurst" "Install_Dir" "$INSTDIR"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Steamhurst" "DisplayName" "Steamhurst"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Steamhurst" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Steamhurst" "Publisher" "Axpredate"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Steamhurst" "DisplayIcon" "$INSTDIR\steamhurst.exe"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Steamhurst" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Steamhurst" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Steamhurst" "NoModify" 1
  WriteRegDWORD HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Steamhurst" "NoRepair" 1
SectionEnd

Section "Start Menu shortcut" SecStartMenu
  CreateDirectory "$SMPROGRAMS\Steamhurst"
  CreateShortcut "$SMPROGRAMS\Steamhurst\Steamhurst.lnk" "$INSTDIR\steamhurst.exe"
  CreateShortcut "$SMPROGRAMS\Steamhurst\Uninstall Steamhurst.lnk" "$INSTDIR\uninstall.exe"
SectionEnd

Section "Desktop shortcut" SecDesktop
  CreateShortcut "$DESKTOP\Steamhurst.lnk" "$INSTDIR\steamhurst.exe"
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\steamhurst.exe"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\SECURITY.md"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Steamhurst\Steamhurst.lnk"
  Delete "$SMPROGRAMS\Steamhurst\Uninstall Steamhurst.lnk"
  RMDir "$SMPROGRAMS\Steamhurst"
  Delete "$DESKTOP\Steamhurst.lnk"
  DeleteRegKey HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Steamhurst"
  DeleteRegKey HKLM "Software\Steamhurst"
SectionEnd
