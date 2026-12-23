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
; Fixed per-user folder. A new version finds the old install and replaces it there, so a PC
; does not keep two copies. There is no folder page on purpose.
InstallDir "$LOCALAPPDATA\Programs\Steamhurst"
RequestExecutionLevel user
ShowInstDetails show
ShowUninstDetails show

Page components
Page instfiles

UninstPage uninstConfirm
UninstPage instfiles

Var DefaultDir
Var OldDir
Var OtherDir

Function .onInit
  StrCpy $DefaultDir "$LOCALAPPDATA\Programs\Steamhurst"
  StrCpy $OldDir ""
  StrCpy $OtherDir ""

  ; Find the old install folder from the previous installer records (per-user, then machine).
  ReadRegStr $0 HKCU "Software\Steamhurst" "Install_Dir"
  StrCmp $0 "" 0 check_old_file
  ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Steamhurst" "InstallLocation"
  StrCmp $0 "" 0 check_old_file
  ReadRegStr $0 HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Steamhurst" "InstallLocation"
check_old_file:
  StrCmp $0 "" 0 check_old_exists
  Goto check_default
check_old_exists:
  IfFileExists "$0\steamhurst.exe" 0 check_default
  StrCpy $OldDir "$0"

check_default:
  ; A copy in the default folder is replaced there. When the old install is somewhere else,
  ; the copy in the default folder is an extra copy and gets removed.
  IfFileExists "$DefaultDir\steamhurst.exe" 0 check_programs
  StrCmp $OldDir "" 0 default_extra
  StrCpy $OldDir "$DefaultDir"
  Goto check_programs
default_extra:
  StrCpy $OtherDir "$DefaultDir"
  Goto check_programs

check_programs:
  ; Old copies outside the per-user folder cannot be written without admin rights, so they
  ; are only removed. The new version goes to the old install folder or the default folder.
  IfFileExists "$PROGRAMFILES\Steamhurst\steamhurst.exe" 0 check_programs32
  StrCpy $0 "$PROGRAMFILES\Steamhurst"
  Goto programs_found
check_programs32:
  IfFileExists "$PROGRAMFILES32\Steamhurst\steamhurst.exe" 0 choose_dir
  StrCpy $0 "$PROGRAMFILES32\Steamhurst"
programs_found:
  StrCmp $OtherDir "" 0 choose_dir
  StrCpy $OtherDir "$0"

choose_dir:
  StrCmp $OldDir "" 0 use_old
  StrCpy $INSTDIR "$DefaultDir"
  Goto check_other
use_old:
  StrCpy $INSTDIR "$OldDir"
check_other:
  StrCmp $OtherDir "" done
  StrCmp $OtherDir $INSTDIR 0 done
  StrCpy $OtherDir ""
done:
FunctionEnd

Section "Steamhurst (required)" SecMain
  SectionIn RO
  ; Remove an old copy in a different folder so only one Steamhurst stays on the PC.
  StrCmp $OtherDir "" no_other_copy
  Delete "$OtherDir\steamhurst.exe"
  Delete "$OtherDir\README.md"
  Delete "$OtherDir\LICENSE"
  Delete "$OtherDir\SECURITY.md"
  Delete "$OtherDir\uninstall.exe"
  RMDir "$OtherDir"
no_other_copy:
  SetOutPath "$INSTDIR"
  File "../../dist/steamhurst-windows-x64/steamhurst.exe"
  File "../../dist/steamhurst-windows-x64/README.md"
  File "../../dist/steamhurst-windows-x64/LICENSE"
  File "../../dist/steamhurst-windows-x64/SECURITY.md"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  WriteRegStr HKCU "Software\Steamhurst" "Install_Dir" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Steamhurst" "DisplayName" "Steamhurst"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Steamhurst" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Steamhurst" "Publisher" "Axpredate"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Steamhurst" "DisplayIcon" "$INSTDIR\steamhurst.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Steamhurst" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Steamhurst" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Steamhurst" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Steamhurst" "NoRepair" 1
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
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Steamhurst"
  DeleteRegKey HKCU "Software\Steamhurst"
SectionEnd

Function .onInstSuccess
  IfSilent +2
  ExecShell "open" "$INSTDIR\steamhurst.exe"
FunctionEnd
