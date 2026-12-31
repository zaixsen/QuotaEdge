Unicode True
!define VERSION "1.8.0"
!include "FileFunc.nsh"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Quota Edge"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "Quota Edge for Windows x64"
VIAddVersionKey "LegalCopyright" "Quota Edge contributors"
!include "MUI2.nsh"
!include "x64.nsh"
Name "Quota Edge"
OutFile "QuotaEdge-${VERSION}-x64-Setup.exe"
RequestExecutionLevel user
!define REGKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\QuotaEdge"
!ifdef QE_LOCAL_INSTALL_DIR
  InstallDir "${QE_LOCAL_INSTALL_DIR}"
!else
  InstallDir "$LOCALAPPDATA\Programs\Quota Edge"
  InstallDirRegKey HKCU "${REGKEY}" "InstallLocation"
!endif
SetCompressor /SOLID lzma
ShowInstDetails show
!define MUI_FINISHPAGE_RUN "$INSTDIR\quota-edge.exe"
!define MUI_FINISHPAGE_TEXT "已安装 Quota Edge。请先安装并登录 Codex，程序会自动读取账户可用的额度。安装版默认会自动更新并重启，可在右键菜单「启动与更新」中关闭。临期自动用卡需要单独开启。"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"


Var Updating
Var Portable
Var Stage
Var Previous

Function .onInit
  !ifdef QE_LOCAL_INSTALL_DIR
    StrCpy $INSTDIR "${QE_LOCAL_INSTALL_DIR}"
  !endif
  ${IfNot} ${RunningX64}
    MessageBox MB_OK "需要 64 位 Windows。" /SD IDOK
    Abort
  ${EndIf}
  StrCpy $Updating 0
  StrCpy $Portable 0
  IfSilent 0 manual
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/UPDATE" $1
  IfErrors manual
  StrCpy $Updating 1
  ClearErrors
  ${GetOptions} $0 "/PORTABLE" $1
  IfErrors +2
    StrCpy $Portable 1
  ClearErrors
  ; A verified update starts before the client releases its single-instance window.
  StrCpy $2 120
  wait_client:
    FindWindow $0 "QuotaEdge1" "Quota Edge"
    StrCmp $0 0 done
    Sleep 100
    IntOp $2 $2 - 1
    IntCmp $2 0 busy wait_client wait_client
  busy:
    SetErrorLevel 4
    Abort
  manual:
    FindWindow $0 "QuotaEdge1" "Quota Edge"
    StrCmp $0 0 done
    MessageBox MB_OK "请先从托盘退出 Quota Edge，再运行安装包。" /SD IDOK
    Abort
  done:
FunctionEnd

Section
  SetOutPath "$INSTDIR"
  ; Extract into a unique file beside the executable before changing the old copy.
  ClearErrors
  GetTempFileName $Stage "$INSTDIR"
  IfErrors keep_old
  File /oname=$Stage "target\release\quota-edge.exe"
  IfErrors keep_old
  StrCpy $Previous ""
  IfFileExists "$INSTDIR\quota-edge.exe" save_previous no_previous
  save_previous:
    GetTempFileName $Previous "$INSTDIR"
    IfErrors keep_old
    Delete "$Previous"
    StrCpy $2 100
    wait_unlock:
      ClearErrors
      Rename "$INSTDIR\quota-edge.exe" "$Previous"
      IfErrors 0 install
      Sleep 100
      IntOp $2 $2 - 1
      IntCmp $2 0 keep_old wait_unlock wait_unlock
  no_previous:
    StrCmp $Updating 1 keep_old
  install:
    ClearErrors
    Rename "$Stage" "$INSTDIR\quota-edge.exe"
    IfErrors restore
    StrCmp $Updating 1 restart register
  restart:
    ClearErrors
    Exec '"$INSTDIR\quota-edge.exe"'
    IfErrors rollback
    StrCpy $2 120
    wait_window:
      FindWindow $0 "QuotaEdge1" "Quota Edge"
      StrCmp $0 0 +1 register
      Sleep 100
      IntOp $2 $2 - 1
      IntCmp $2 0 rollback wait_window wait_window
  register:
    StrCmp $Previous "" +2
      Delete "$Previous"
    StrCmp $Portable 1 done
    File "LICENSE"
    File "THIRD-PARTY-NOTICES.txt"
    WriteUninstaller "$INSTDIR\Uninstall.exe"
    FileOpen $0 "$INSTDIR\.quota-edge-installed" w
    FileWrite $0 "${VERSION}"
    FileClose $0
    ${GetRoot} "$INSTDIR" $0
    ${GetRoot} "$LOCALAPPDATA" $1
    StrCmp $0 $1 0 +2
      CreateShortcut "$SMPROGRAMS\Quota Edge.lnk" "$INSTDIR\quota-edge.exe"
    WriteRegStr HKCU "${REGKEY}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${REGKEY}" "DisplayName" "Quota Edge"
    WriteRegStr HKCU "${REGKEY}" "Publisher" "zaixsen"
    WriteRegStr HKCU "${REGKEY}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${REGKEY}" "DisplayIcon" "$INSTDIR\quota-edge.exe"
    WriteRegStr HKCU "${REGKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
    WriteRegDWORD HKCU "${REGKEY}" "NoModify" 1
    WriteRegDWORD HKCU "${REGKEY}" "NoRepair" 1
    Goto done
  rollback:
    ClearErrors
    Rename "$INSTDIR\quota-edge.exe" "$Stage"
    IfErrors failed
  restore:
    StrCmp $Previous "" keep_old
    ClearErrors
    Rename "$Previous" "$INSTDIR\quota-edge.exe"
    IfErrors failed
  keep_old:
    StrCmp $Stage "" +2
      Delete "$Stage"
    StrCmp $Updating 1 0 failed
    IfFileExists "$INSTDIR\quota-edge.exe" 0 failed
      Exec '"$INSTDIR\quota-edge.exe"'
  failed:
    SetErrorLevel 5
    Abort "无法更新 Quota Edge，请检查安装目录。"
  done:
SectionEnd


Section "Uninstall"
  FindWindow $0 "QuotaEdge1" "Quota Edge"
  StrCmp $0 0 stopped
  MessageBox MB_OK "请先从托盘退出 Quota Edge，再卸载。" /SD IDOK
  Abort
  stopped:
  ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Quota Edge"
  StrCmp $0 '"$INSTDIR\quota-edge.exe"' 0 +2
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Quota Edge"
  ${GetRoot} "$INSTDIR" $0
  ${GetRoot} "$LOCALAPPDATA" $1
  StrCmp $0 $1 0 +2
    Delete "$SMPROGRAMS\Quota Edge.lnk"
  Delete "$INSTDIR\quota-edge.exe"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\THIRD-PARTY-NOTICES.txt"
  Delete "$INSTDIR\Uninstall.exe"
  Delete "$INSTDIR\.quota-edge-installed"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${REGKEY}"
SectionEnd
