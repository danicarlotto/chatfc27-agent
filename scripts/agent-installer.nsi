Unicode True
RequestExecutionLevel user

!include "MUI2.nsh"
!include "WinVer.nsh"
!include "x64.nsh"

!define VERSION "2.0.0"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\ChatFC27"

Name "ChatFC27"
OutFile "..\dist\ChatFC27-Agente-Windows-x64.exe"
InstallDir "$LOCALAPPDATA\Programs\ChatFC27"
InstallDirRegKey HKCU "${UNINSTALL_KEY}" "InstallLocation"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "ChatFC27"
VIAddVersionKey "CompanyName" "ChatFC27"
VIAddVersionKey "LegalCopyright" "ChatFC27"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "ChatFC27 Windows Installer"

!define MUI_ICON "..\agent\ChatFC27.ico"
!define MUI_UNICON "..\agent\ChatFC27.ico"
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_TEXT "$(LaunchAgentText)"
!define MUI_FINISHPAGE_RUN_FUNCTION LaunchAgent
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "PortugueseBR"

LangString LaunchAgentText ${LANG_ENGLISH} "Open the ChatFC27 agent"
LangString LaunchAgentText ${LANG_PORTUGUESEBR} "Abrir o agente do ChatFC27"
LangString UnsupportedWindows ${LANG_ENGLISH} "ChatFC27 requires Windows 10 or later with support for x64 apps."
LangString UnsupportedWindows ${LANG_PORTUGUESEBR} "O ChatFC27 precisa do Windows 10 ou mais recente com suporte a aplicativos x64."
LangString AgentRunning ${LANG_ENGLISH} "Right-click the ChatFC27 icon in the notification area, choose Exit, then click Retry."
LangString AgentRunning ${LANG_PORTUGUESEBR} "Clique com o botão direito no ícone do ChatFC27 perto do relógio, escolha Sair e clique em Tentar novamente."
LangString SetupRunning ${LANG_ENGLISH} "ChatFC27 is already being installed or uninstalled."
LangString SetupRunning ${LANG_PORTUGUESEBR} "O ChatFC27 já está sendo instalado ou desinstalado."
LangString SetupFailed ${LANG_ENGLISH} "Windows could not finish installing ChatFC27. Close setup and try again."
LangString SetupFailed ${LANG_PORTUGUESEBR} "O Windows não conseguiu concluir a instalação do ChatFC27. Feche o instalador e tente de novo."

!macro CheckSetupAndAgent
    ; Keep the mutex open until Setup or Uninstall exits.
    System::Call 'kernel32::CreateMutexW(p 0, i 0, w "Local\ChatFC27.Setup") p.r0 ?e'
    Pop $1
    ${If} $0 == 0
        SetErrorLevel 2
        Abort
    ${EndIf}
    ${If} $1 == 183
        MessageBox MB_OK|MB_ICONEXCLAMATION "$(SetupRunning)" /SD IDOK
        SetErrorLevel 2
        Abort
    ${EndIf}

check_agent:
    System::Call 'kernel32::OpenMutexW(i 0x00100000, i 0, w "Local\ChatFC27.Tray") p.r0'
    ${If} $0 != 0
        System::Call 'kernel32::CloseHandle(p r0)'
        MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(AgentRunning)" /SD IDCANCEL IDRETRY check_agent
        SetErrorLevel 2
        Abort
    ${EndIf}
!macroend

Function .onInit
    ${If} ${AtLeastWin10}
    ${AndIf} ${IsNativeAMD64}
        Goto supported
    ${EndIf}
    ${If} ${AtLeastWin11}
    ${AndIf} ${IsNativeARM64}
        Goto supported
    ${EndIf}
    MessageBox MB_OK|MB_ICONEXCLAMATION "$(UnsupportedWindows)" /SD IDOK
    SetErrorLevel 2
    Abort
supported:
    !insertmacro CheckSetupAndAgent
FunctionEnd

Function un.onInit
    !insertmacro CheckSetupAndAgent
FunctionEnd

!macro SyncLiveEditorAutorun mode
    ClearErrors
    SetRegView 64
    ReadRegStr $0 HKLM "SOFTWARE\Live Editor\FC 27" "Data Dir"
    ${If} $0 == ""
        SetRegView 32
        ReadRegStr $0 HKLM "SOFTWARE\Live Editor\FC 27" "Data Dir"
    ${EndIf}
    SetRegView 32
    ${If} $0 == ""
        ${If} ${FileExists} "C:\FC 27 Live Editor\lua\*.*"
            StrCpy $0 "C:\FC 27 Live Editor"
        ${EndIf}
    ${EndIf}
    ${If} $0 != ""
    ${AndIf} ${FileExists} "$0\*.*"
        !if "${mode}" == "install"
            CreateDirectory "$0\lua"
            CreateDirectory "$0\lua\autorun"
            SetOutPath "$0\lua\autorun"
            File "/oname=chatfc27-apply-overall.lua" "..\agent\live\apply-overall.lua"
            SetOutPath "$INSTDIR"
        !else
            Delete "$0\lua\autorun\chatfc27-apply-overall.lua"
        !endif
    ${EndIf}
    ClearErrors
!macroend

Function LaunchAgent
    ExecShell "open" "$DESKTOP\ChatFC27.lnk"
FunctionEnd

Section
    SetOutPath "$INSTDIR"
    File "..\dist\ChatFC27.exe"
    File "..\agent\ChatFC27.ps1"
    File "..\agent\BrowserLink.ps1"
    File "..\agent\Sync.ps1"
    File "..\agent\Diagnostics.ps1"
    File "..\agent\LiveSync.ps1"
    File "..\agent\chatfc27-codec.exe"
    File "..\agent\ChatFC27.ico"
    File "..\agent\README.md"
    SetOutPath "$INSTDIR\live"
    File "..\agent\live\apply-overall.lua"
    File "..\agent\live\capture.lua"
    File "..\agent\live\export_heads.lua"
    File "..\agent\live\README.md"

    SetOutPath "$INSTDIR"
    IfErrors install_failed
    FileOpen $0 "$INSTDIR\agent-version.txt" w
    IfErrors install_failed
    FileWrite $0 "${VERSION}"
    FileClose $0
    IfErrors install_failed
    WriteUninstaller "$INSTDIR\Desinstalar.exe"
    CreateShortCut "$DESKTOP\ChatFC27.lnk" "$INSTDIR\ChatFC27.exe" "" "$INSTDIR\ChatFC27.exe"
    CreateShortCut "$SMPROGRAMS\ChatFC27.lnk" "$INSTDIR\ChatFC27.exe" "" "$INSTDIR\ChatFC27.exe"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "ChatFC27"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\ChatFC27.exe"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "ChatFC27"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '$\"$INSTDIR\Desinstalar.exe$\"'
    WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
    WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
    WriteRegStr HKCU "Software\Classes\chatfc27" "" "URL:ChatFC27"
    WriteRegStr HKCU "Software\Classes\chatfc27" "URL Protocol" ""
    WriteRegStr HKCU "Software\Classes\chatfc27\shell\open\command" "" '$\"$INSTDIR\ChatFC27.exe$\" $\"%1$\"' 
    IfErrors install_failed
    ; The agent installs the Live Editor script only if the user keeps that option checked in setup.
    Goto done

install_failed:
    MessageBox MB_OK|MB_ICONSTOP "$(SetupFailed)" /SD IDOK
    SetErrorLevel 2
    Abort
done:
SectionEnd

Section "Uninstall"
    Delete "$DESKTOP\ChatFC27.lnk"
    Delete "$SMPROGRAMS\ChatFC27.lnk"
    Delete "$INSTDIR\ChatFC27.exe"
    Delete "$INSTDIR\ChatFC27.ps1"
    Delete "$INSTDIR\agent-version.txt"
    Delete "$INSTDIR\BrowserLink.ps1"
    Delete "$INSTDIR\Sync.ps1"
    Delete "$INSTDIR\Diagnostics.ps1"
    Delete "$INSTDIR\LiveSync.ps1"
    Delete "$INSTDIR\chatfc27-codec.exe"
    Delete "$INSTDIR\ChatFC27.ico"
    Delete "$INSTDIR\README.md"
    Delete "$INSTDIR\live\apply-overall.lua"
    Delete "$INSTDIR\live\capture.lua"
    Delete "$INSTDIR\live\export_heads.lua"
    Delete "$INSTDIR\live\probe-ratings.lua"
    Delete "$INSTDIR\live\README.md"
    !insertmacro SyncLiveEditorAutorun "uninstall"
    Delete "$INSTDIR\Desinstalar.exe"
    RMDir "$INSTDIR\live"
    RMDir "$INSTDIR"
    DeleteRegKey HKCU "Software\Classes\chatfc27"
    DeleteRegKey HKCU "${UNINSTALL_KEY}"
SectionEnd
