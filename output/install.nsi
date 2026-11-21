; weasel installation script
!include FileFunc.nsh
!include LogicLib.nsh
!define MUI_FONT "Microsoft Yahei UI"
!define MUI_FONTSIZE 9
!include MUI2.nsh
!include x64.nsh
!include winVer.nsh
!include nsDialogs.nsh

Unicode true
ManifestDPIAware true
SetFont "Microsoft Yahei UI" 9

;--------------------------------
; General

!ifndef WEASEL_VERSION
!define WEASEL_VERSION 0.1.0
!endif

!ifndef WEASEL_BUILD
!define WEASEL_BUILD 0
!endif

!define WEASEL_ROOT $INSTDIR\hrime-${WEASEL_VERSION}
!define REG_UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Weasel"

; The name of the installer
Name "轻韵 Hydrogen-Rime ${WEASEL_VERSION}"

; The file to write
OutFile "archives\hrime-${PRODUCT_VERSION}-installer.exe"

VIProductVersion "${WEASEL_VERSION}.${WEASEL_BUILD}"
VIAddVersionKey /LANG=2052 "ProductName" "轻韵 Hydrogen-Rime"
VIAddVersionKey /LANG=2052 "Comments" "Powered by RIME | 中州韵输入法引擎"
VIAddVersionKey /LANG=2052 "CompanyName" "PanDaDaTech"
VIAddVersionKey /LANG=2052 "LegalCopyright" "Copyleft RIME Developers"
VIAddVersionKey /LANG=2052 "FileDescription" "轻韵输入法"
VIAddVersionKey /LANG=2052 "FileVersion" "${WEASEL_VERSION}"

!define MUI_ICON ..\resource\weasel.ico
SetCompressor /SOLID lzma

; Request application privileges for Windows Vista
RequestExecutionLevel admin

;--------------------------------

; Variables
Var RimeUserDir
Var RimeUserDirText
Var RimeUserDirDialog
Var RimeModePy
Var RimeModeWb
Var RimeModeHs
Var RimeWordAssoc
Var InputMode
Var WordAssoc

;--------------------------------

; Pages

!insertmacro MUI_PAGE_LICENSE "LICENSE.txt"
!insertmacro MUI_PAGE_DIRECTORY
Page custom RimeUserDirPage RimeUserDirPageLeave
Page custom RimeFeaturesPage RimeFeaturesPageLeave
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_UNPAGE_FINISH

;--------------------------------

; Languages

!insertmacro MUI_LANGUAGE "SimpChinese"
LangString DISPLAYNAME ${LANG_SIMPCHINESE} "轻韵 Hydrogen-Rime"
LangString LNKFORMANUAL ${LANG_SIMPCHINESE} "【轻韵】说明书"
LangString LNKFORSETTING ${LANG_SIMPCHINESE} "【轻韵】输入法设置"
LangString LNKFORDICT ${LANG_SIMPCHINESE} "【轻韵】用户词典管理"
LangString LNKFORSYNC ${LANG_SIMPCHINESE} "【轻韵】用户数据同步"
LangString LNKFORDEPLOY ${LANG_SIMPCHINESE} "【轻韵】重新部署"
LangString LNKFORSERVER ${LANG_SIMPCHINESE} "轻韵算法服务"
LangString LNKFORUSERFOLDER ${LANG_SIMPCHINESE} "【轻韵】用户文件夹"
LangString LNKFORAPPFOLDER ${LANG_SIMPCHINESE} "【轻韵】程序文件夹"
LangString LNKFORSETUP ${LANG_SIMPCHINESE} "【轻韵】安装选项"
LangString LNKFORUNINSTALL ${LANG_SIMPCHINESE} "卸载轻韵"
LangString CONFIRMATION ${LANG_SIMPCHINESE} '安装前，请先卸载旧版本的轻韵。$\n$\n点击 "确定" 移除旧版本，或点击 "取消" 放弃本次安装。'
LangString SYSTEMVERSIONNOTOK ${LANG_SIMPCHINESE} "您的系统不被支持，最低系统要求：Windows 8.1"

!insertmacro MUI_LANGUAGE "English"
LangString DISPLAYNAME ${LANG_ENGLISH} "Hydrogen-Rime"
LangString LNKFORMANUAL ${LANG_ENGLISH} "Hydrogen-Rime Manual"
LangString LNKFORSETTING ${LANG_ENGLISH} "Hydrogen-Rime Settings"
LangString LNKFORDICT ${LANG_ENGLISH} "Hydrogen-Rime Dictionary Manager"
LangString LNKFORSYNC ${LANG_ENGLISH} "Hydrogen-Rime Sync User Data"
LangString LNKFORDEPLOY ${LANG_ENGLISH} "Hydrogen-Rime Deploy"
LangString LNKFORSERVER ${LANG_ENGLISH} "Hydrogen-Rime Server"
LangString LNKFORUSERFOLDER ${LANG_ENGLISH} "Hydrogen-Rime User Folder"
LangString LNKFORAPPFOLDER ${LANG_ENGLISH} "Hydrogen-Rime Program Folder"
LangString LNKFORSETUP ${LANG_ENGLISH} "Hydrogen-Rime Installation Options"
LangString LNKFORUNINSTALL ${LANG_ENGLISH} "Uninstall Hydrogen-Rime"
LangString CONFIRMATION ${LANG_ENGLISH} "Before installation, please uninstall the old version of Hydrogen-Rime.$\n$\nPress 'OK' to remove the old version, or 'Cancel' to abort installation."
LangString SYSTEMVERSIONNOTOK ${LANG_ENGLISH} "Your system not supported, minimium system required: Windows 8.1!"

;--------------------------------

; User data directory page

Function RimeUserDirPage
  !insertmacro MUI_HEADER_TEXT "选择 Rime 用户目录" "用于保存用户词典与个人配置。"
  nsDialogs::Create 1018
  Pop $RimeUserDirDialog
  ${If} $RimeUserDirDialog == error
    Abort
  ${EndIf}

  ${NSD_CreateGroupBox} 0 0 100% 44u "Rime 用户目录"
  Pop $0

  ${NSD_CreateText} 6% 14u 68% 12u "$RimeUserDir"
  Pop $RimeUserDirText

  ${NSD_CreateButton} 76% 14u 18% 12u "浏览…"
  Pop $0
  ${NSD_OnClick} $0 RimeUserDirBrowse

  nsDialogs::Show
FunctionEnd

Function RimeUserDirBrowse
  ${NSD_GetText} $RimeUserDirText $0
  nsDialogs::SelectFolderDialog "选择 Rime 用户目录" "$0"
  Pop $0
  ${If} $0 != error
    ${NSD_SetText} $RimeUserDirText "$0"
  ${EndIf}
FunctionEnd

Function RimeUserDirPageLeave
  ${NSD_GetText} $RimeUserDirText $RimeUserDir
FunctionEnd

;--------------------------------
; Feature selection page (input mode + word association)

Function RimeFeaturesPage
  !insertmacro MUI_HEADER_TEXT "选择功能" "选择输入模式与词语联想。"
  nsDialogs::Create 1018
  Pop $0
  ${If} $0 == error
    Abort
  ${EndIf}

  ${NSD_CreateGroupBox} 0 0 100% 52u "输入模式"
  Pop $0
  ${NSD_CreateRadioButton} 6% 14u 88% 10u "纯拼音输入（薄荷拼音）"
  Pop $RimeModePy
  ${NSD_CreateRadioButton} 6% 26u 88% 10u "纯五笔输入（五笔86 / 五笔98）"
  Pop $RimeModeWb
  ${NSD_CreateRadioButton} 6% 38u 88% 10u "混输模式（五笔 + 拼音）"
  Pop $RimeModeHs
  ${NSD_CreateCheckBox} 0 58u 100% 10u "启用词语联想"
  Pop $RimeWordAssoc

  ${If} $InputMode == "py"
    ${NSD_SetState} $RimeModePy ${BST_CHECKED}
  ${ElseIf} $InputMode == "wb"
    ${NSD_SetState} $RimeModeWb ${BST_CHECKED}
  ${Else}
    ${NSD_SetState} $RimeModeHs ${BST_CHECKED}
  ${EndIf}
  ${If} $WordAssoc == "1"
    ${NSD_SetState} $RimeWordAssoc ${BST_CHECKED}
  ${EndIf}

  nsDialogs::Show
FunctionEnd

Function RimeFeaturesPageLeave
  ${NSD_GetState} $RimeModePy $0
  ${If} $0 == ${BST_CHECKED}
    StrCpy $InputMode "py"
  ${EndIf}
  ${NSD_GetState} $RimeModeWb $0
  ${If} $0 == ${BST_CHECKED}
    StrCpy $InputMode "wb"
  ${EndIf}
  ${NSD_GetState} $RimeModeHs $0
  ${If} $0 == ${BST_CHECKED}
    StrCpy $InputMode "hs"
  ${EndIf}
  ${NSD_GetState} $RimeWordAssoc $0
  ${If} $0 == ${BST_CHECKED}
    StrCpy $WordAssoc "1"
  ${Else}
    StrCpy $WordAssoc "0"
  ${EndIf}
FunctionEnd

Function .onInit
  ; Feature defaults; the command line overrides them. Option names are
  ; case-insensitive (/WB, /wb, /Wb are all accepted). /S is handled by NSIS.
  StrCpy $InputMode "hs"
  StrCpy $WordAssoc "1"
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/PY" $R1
  IfErrors +2 0
  StrCpy $InputMode "py"
  ${GetOptions} $R0 "/WB" $R1
  IfErrors +2 0
  StrCpy $InputMode "wb"
  ${GetOptions} $R0 "/HS" $R1
  IfErrors +2 0
  StrCpy $InputMode "hs"
  ${GetOptions} $R0 "/ASS1" $R1
  IfErrors +2 0
  StrCpy $WordAssoc "1"
  ${GetOptions} $R0 "/ASS0" $R1
  IfErrors +2 0
  StrCpy $WordAssoc "0"
  ${GetOptions} $R0 "/NOASS" $R1
  IfErrors +2 0
  StrCpy $WordAssoc "0"

  ; Silent install keeps the default user directory and skips the page.
  ${IfNot} ${Silent}
    ExpandEnvStrings $RimeUserDir "%APPDATA%\Rime"
  ${EndIf}

  ; if not version >= 8.1, quit and MessageBox(if not silent)
  ${IfNot} ${AtLeastWin8.1}
    IfSilent toquit
    MessageBox MB_OK '$(SYSTEMVERSIONNOTOK)'
toquit:
    Quit
  ${EndIf}

  ReadRegStr $R0 HKLM "Software\Rime\Weasel" "InstallDir"
  StrCmp $R0 "" 0 skip
  ; The default installation directory
  ; install x64 build for NativeARM64_WINDOWS11 and NativeAMD64_WINDOWS11
  ${If} ${AtLeastWin11} ; Windows 11 and above
    ${If} ${IsNativeARM64}
      StrCpy $INSTDIR "$PROGRAMFILES64\Rime"
    ${ElseIf} ${IsNativeAMD64}
      StrCpy $INSTDIR "$PROGRAMFILES64\Rime"
    ${Else}
      StrCpy $INSTDIR "$PROGRAMFILES\Rime"
    ${Endif}
  ; install x64 build for NativeAMD64_BELLOW_WINDOWS11
  ${Else} ; Windows 10 or bellow
    ${If} ${IsNativeAMD64}
      StrCpy $INSTDIR "$PROGRAMFILES64\Rime"
    ${Else}
      StrCpy $INSTDIR "$PROGRAMFILES\Rime"
    ${Endif}
  ${Endif}
skip:
  ReadRegStr $R0 HKLM \
  "Software\Microsoft\Windows\CurrentVersion\Uninstall\Weasel" \
  "UninstallString"
  StrCmp $R0 "" done

  StrCpy $0 "Upgrade"
  IfSilent uninst 0
  MessageBox MB_OKCANCEL|MB_ICONINFORMATION "$(CONFIRMATION)" IDOK uninst
  Abort

uninst:
  ; Backup data directory from previous installation, user files may exist
  ReadRegStr $R1 HKLM SOFTWARE\Rime\Weasel "WeaselRoot"
  StrCmp $R1 "" call_uninstaller
  IfFileExists $R1\data\*.* 0 call_uninstaller
  CreateDirectory $TEMP\weasel-backup
  CopyFiles $R1\data\*.* $TEMP\weasel-backup

call_uninstaller:
  ExecWait '"$R1\WeaselServer.exe" /quit'
  ; Keep TSF profiles during upgrades so Windows does not add a default IME.
  ; Remove registry keys
  DeleteRegKey HKLM SOFTWARE\Rime
  DeleteRegKey HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Weasel"
  ; don't redirect on 64 bit system for auto run setting
  ${If} ${IsNativeARM64}
    SetRegView 64
  ${ElseIf} ${IsNativeAMD64}
    SetRegView 64
  ${Endif}
  DeleteRegValue HKLM "Software\Microsoft\Windows\CurrentVersion\Run" "WeaselServer"
  ; recover back to 32bit view
  SetRegView 32
  ; Remove files and uninstaller
  Delete  "$R1\data\opencc\*.*"
  Delete  "$R1\data\*.*"
  Delete  "$R1\*.*"
  RMDir   "$R1\data\opencc"
  RMDir   "$R1\data"
  RMDir   "$R1"
  SetShellVarContext all
  Delete  "$SMPROGRAMS\$(DISPLAYNAME)\*.*"
  RMDir  "$SMPROGRAMS\$(DISPLAYNAME)"
  ; Prompt reboot
  SetRebootFlag true
  Sleep 800

done:
FunctionEnd

; Registry key to check for directory (so if you install again, it will
; overwrite the old one automatically)
InstallDirRegKey HKLM "Software\Rime\Weasel" "InstallDir"

; The stuff to install
Section "Weasel"

  SectionIn RO

  ; Write the new installation path into the registry
  ; redirect on 64 bit system
  ; HKLM SOFTWARE\WOW6432Node\Rime\Weasel "InstallDir" "$INSTDIR"
  WriteRegStr HKLM SOFTWARE\Rime\Weasel "InstallDir" "$INSTDIR"

  ; Reset INSTDIR for the new version
  StrCpy $INSTDIR "${WEASEL_ROOT}"

  ; Do not launch the old server again after removing its dependencies.
  ${If} $0 != "Upgrade"
    IfFileExists "$INSTDIR\WeaselServer.exe" 0 +2
    ExecWait '"$INSTDIR\WeaselServer.exe" /quit'
  ${EndIf}

  SetOverwrite try
  ; Set output path to the installation directory.
  SetOutPath $INSTDIR

  IfFileExists $TEMP\weasel-backup\*.* 0 program_files
  CreateDirectory $INSTDIR\data
  CopyFiles $TEMP\weasel-backup\*.* $INSTDIR\data
  RMDir /r $TEMP\weasel-backup

program_files:
  File "LICENSE.txt"
  File "README.txt"
  File "7-zip-license.txt"
  File "7z.dll"
  File "7z.exe"
  File "COPYING-curl.txt"
  File "curl.exe"
  File "curl-ca-bundle.crt"
  File "rime-install.bat"
  File "rime-install-config.bat"
  File "start_service.bat"
  File "stop_service.bat"
  File /nonfatal "weasel.dll"
  ${If} ${RunningX64}
    File /nonfatal "weaselx64.dll"
  ${EndIf}
  ${If} ${IsNativeARM64}
    File /nonfatal "weaselARM.dll"
    File /nonfatal "weaselARM64.dll"
    File /nonfatal "weaselARM64X.dll"
  ${EndIf}
  ; install x64 build for NativeARM64_WINDOWS11 and NativeAMD64_WINDOWS11
  ${If} ${AtLeastWin11} ; Windows 11 and above
    ${If} ${IsNativeARM64}
      File "WeaselDeployer.exe"
      File "WeaselServer.exe"
      File "rime.dll"
    ${ElseIf} ${IsNativeAMD64}
      File "WeaselDeployer.exe"
      File "WeaselServer.exe"
      File "rime.dll"
    ${Else}
      File "Win32\WeaselDeployer.exe"
      File "Win32\WeaselServer.exe"
      File "Win32\rime.dll"
    ${Endif}
  ; install x64 build for NativeAMD64_BELLOW_WINDOWS11
  ${Else} ; Windows 10 or bellow
    ${If} ${IsNativeAMD64}
      File "WeaselDeployer.exe"
      File "WeaselServer.exe"
      File "rime.dll"
    ${Else}
      File "Win32\WeaselDeployer.exe"
      File "Win32\WeaselServer.exe"
      File "Win32\rime.dll"
    ${Endif}
  ${Endif}

  File "WeaselSetup.exe"
  File "WeaselLanguageProfile.ps1"
  ; shared data files (recurse so cn_dicts/en_dicts/lua/opencc are included)
  SetOutPath $INSTDIR\data
  File /r "data\*.*"

  SetOutPath $INSTDIR

  ; Write the user data directory chosen during setup (empty = default).
  ${If} $RimeUserDir != ""
    WriteRegStr HKCU "Software\Rime\Weasel" "RimeUserDir" "$RimeUserDir"
  ${EndIf}

  ; Write the feature selection for the deployer to consume.
  WriteRegStr HKCU "Software\Rime\Weasel" "InputMode" "$InputMode"
  WriteRegStr HKCU "Software\Rime\Weasel" "WordAssoc" "$WordAssoc"

  ; Install the language profile silently; no interactive prompt.
  ExecWait '"$INSTDIR\WeaselSetup.exe" /i'

  ; Write the uninstall keys for Windows
  WriteRegStr HKLM "${REG_UNINST_KEY}" "DisplayName" "$(DISPLAYNAME)"
  WriteRegStr HKLM "${REG_UNINST_KEY}" "DisplayIcon" '"$INSTDIR\WeaselServer.exe"'
  WriteRegStr HKLM "${REG_UNINST_KEY}" "DisplayVersion" "${WEASEL_VERSION}.${WEASEL_BUILD}"
  WriteRegStr HKLM "${REG_UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKLM "${REG_UNINST_KEY}" "Publisher" "PanDaDaTech"
  WriteRegStr HKLM "${REG_UNINST_KEY}" "URLInfoAbout" "https://github.com/PanDaDaTech/Hydrogen-Rime"
  WriteRegStr HKLM "${REG_UNINST_KEY}" "HelpLink" "https://github.com/PanDaDaTech/Hydrogen-Rime#readme"
  WriteRegDWORD HKLM "${REG_UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${REG_UNINST_KEY}" "NoRepair" 1
  WriteUninstaller "$INSTDIR\uninstall.exe"

  ; Deploy the workspace (silent).
  ExecWait "$INSTDIR\WeaselDeployer.exe /deploy"

  ; don't redirect on 64 bit system for auto run setting
  ${If} ${IsNativeARM64}
    SetRegView 64
  ${ElseIf} ${IsNativeAMD64}
    SetRegView 64
  ${Endif}
  ; Write autorun key
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Run" "WeaselServer" "$INSTDIR\WeaselServer.exe"
  ; Start WeaselServer
  Exec "$INSTDIR\WeaselServer.exe"

  ; On WinPE the shell may have loaded the TSF DLL half-initialised during
  ; installation; restart Explorer so it reloads it cleanly. MiniNT is the
  ; canonical marker, but some PE builds strip it, so fall back to the
  ; PE-only loader binaries.
  StrCpy $R9 ""
  ClearErrors
  EnumRegKey $R9 HKLM "SYSTEM\CurrentControlSet\Control\MiniNT" 0
  StrCmp $R9 "" 0 pe_restart_explorer
  IfErrors pe_restart_explorer
  IfFileExists "$SYSDIR\wpeinit.exe" pe_restart_explorer
  IfFileExists "$SYSDIR\winpeshl.exe" pe_restart_explorer
  Goto no_pe_restart
pe_restart_explorer:
  ; ctfmon keeps the previously installed WeaselTSF.dll loaded for the whole
  ; session (it is started on demand, not at PE boot). Kill it first so the
  ; next text input reloads the freshly installed DLL; it restarts on demand.
  ExecWait 'taskkill /f /im ctfmon.exe'
  ExecWait 'taskkill /f /im explorer.exe'
  Sleep 800
  Exec 'explorer.exe'
no_pe_restart:

  ; Prompt reboot
  StrCmp $0 "Upgrade" 0 +2
  SetRebootFlag true

SectionEnd

; Optional section (can be disabled by the user)
Section "Start Menu Shortcuts"
  SetShellVarContext all
  CreateDirectory "$SMPROGRAMS\$(DISPLAYNAME)"
  CreateShortCut "$SMPROGRAMS\$(DISPLAYNAME)\$(LNKFORMANUAL).lnk" "$INSTDIR\README.txt"
  CreateShortCut "$SMPROGRAMS\$(DISPLAYNAME)\$(LNKFORSETTING).lnk" "$INSTDIR\WeaselDeployer.exe" "" "$SYSDIR\shell32.dll" 21
  CreateShortCut "$SMPROGRAMS\$(DISPLAYNAME)\$(LNKFORDICT).lnk" "$INSTDIR\WeaselDeployer.exe" "/dict" "$SYSDIR\shell32.dll" 6
  CreateShortCut "$SMPROGRAMS\$(DISPLAYNAME)\$(LNKFORSYNC).lnk" "$INSTDIR\WeaselDeployer.exe" "/sync" "$SYSDIR\shell32.dll" 26
  CreateShortCut "$SMPROGRAMS\$(DISPLAYNAME)\$(LNKFORDEPLOY).lnk" "$INSTDIR\WeaselDeployer.exe" "/deploy" "$SYSDIR\shell32.dll" 144
  CreateShortCut "$SMPROGRAMS\$(DISPLAYNAME)\$(LNKFORSERVER).lnk" "$INSTDIR\WeaselServer.exe" "" "$INSTDIR\WeaselServer.exe" 0
  CreateShortCut "$SMPROGRAMS\$(DISPLAYNAME)\$(LNKFORUSERFOLDER).lnk" "$INSTDIR\WeaselServer.exe" "/userdir" "$SYSDIR\shell32.dll" 126
  CreateShortCut "$SMPROGRAMS\$(DISPLAYNAME)\$(LNKFORAPPFOLDER).lnk" "$INSTDIR\WeaselServer.exe" "/weaseldir" "$SYSDIR\shell32.dll" 19
  CreateShortCut "$SMPROGRAMS\$(DISPLAYNAME)\$(LNKFORSETUP).lnk" "$INSTDIR\WeaselSetup.exe" "" "$SYSDIR\shell32.dll" 162
  CreateShortCut "$SMPROGRAMS\$(DISPLAYNAME)\$(LNKFORUNINSTALL).lnk" "$INSTDIR\uninstall.exe" "" "$INSTDIR\uninstall.exe" 0

SectionEnd

;--------------------------------

; Uninstaller

Section "Uninstall"

  ExecWait '"$INSTDIR\WeaselServer.exe" /quit'

  ExecWait '"$INSTDIR\WeaselSetup.exe" /u'

  ; Remove registry keys
  DeleteRegKey HKLM SOFTWARE\Rime
  DeleteRegKey HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Weasel"
  ; don't redirect on 64 bit system for auto run setting
  ${If} ${IsNativeARM64}
    SetRegView 64
  ${ElseIf} ${IsNativeAMD64}
    SetRegView 64
  ${Endif}
  DeleteRegValue HKLM "Software\Microsoft\Windows\CurrentVersion\Run" "WeaselServer"

  ; Remove files and uninstaller
  SetOutPath $TEMP
  RMDir /r "$INSTDIR\data"
  Delete  "$INSTDIR\*.*"
  RMDir  "$INSTDIR"
  SetShellVarContext all
  Delete  "$SMPROGRAMS\$(DISPLAYNAME)\*.*"
  RMDir  "$SMPROGRAMS\$(DISPLAYNAME)"

  ; Prompt reboot
  SetRebootFlag true

SectionEnd
