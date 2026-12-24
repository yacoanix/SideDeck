; SideDeck NSIS installer hooks (see bundle.windows.nsis.installerHooks). The installer is
; per-machine only, so it always runs elevated.
;
; - Install folder: only under Program Files. The sensor service runs as SYSTEM and the installer
;   runs programs from the folder, so no normal user may write to it. The directory page does not
;   let the user go on with another folder, and NSIS_HOOK_PREINSTALL checks again for the
;   installs that skip the page (/S, /P). Both use install-dir.nsh.
;
; - NSIS_HOOK_POSTINSTALL / NSIS_HOOK_POSTUNINSTALL: the sensor service, PawnIO and the Windows
;   Firewall rules of Wi-Fi mode (see docs/architecture.md). The steps of the service and of
;   PawnIO are in sidedeck-sensors.exe (setup-install, setup-pawnio, setup-remove), where they
;   are tested; this file only runs them and reports.
;
; Language is chosen at runtime ($LANGUAGE 1034 = Spanish, anything else = English), because
; the hooks are included before the language files are loaded.

; Filled by scripts/prepare-bundle.mjs before bundling.
!define SIDEDECK_EXTRAS "${TAURIDIR}\bundle-extras"
!if /FileExists "${SIDEDECK_EXTRAS}\sidedeck-sensors.exe"
!else
  !error "bundle-extras is empty: run `node scripts/prepare-bundle.mjs` (tauri build does)"
!endif

!macro SideDeckPickText OUTVAR ENGLISH SPANISH
  ${If} $LANGUAGE = 1034
    StrCpy ${OUTVAR} "${SPANISH}"
  ${Else}
    StrCpy ${OUTVAR} "${ENGLISH}"
  ${EndIf}
!macroend

!include "${TAURIDIR}\windows\install-dir.nsh"

!macro SideDeckPickInstallDirReason OUTVAR
  !insertmacro SideDeckPickText ${OUTVAR} \
    "SideDeck must be installed in a folder inside $PROGRAMFILES64, because its sensor service runs with system rights and other folders can be modified by any program." \
    "SideDeck debe instalarse en una carpeta dentro de $PROGRAMFILES64, porque su servicio de sensores funciona con permisos del sistema y otras carpetas las puede modificar cualquier programa."
!macroend

; The text at the top of the directory page. These hooks are included before the pages, so the
; define reaches that page; the language is only known at runtime, hence the variable.
Var SideDeckDirText
!define MUI_DIRECTORYPAGE_TEXT_TOP "$SideDeckDirText"
!define MUI_CUSTOMFUNCTION_GUIINIT SideDeckGuiInit

Function SideDeckGuiInit
  !insertmacro SideDeckPickInstallDirReason $SideDeckDirText
FunctionEnd

; Runs on every change of the folder on the directory page. Abort disables the Install button.
Function .onVerifyInstDir
  Push $R6
  Call SideDeckCheckInstDir
  Pop $R6
  ${If} $R6 != 1
    Pop $R6
    Abort
  ${EndIf}
  Pop $R6
FunctionEnd

; Shown in the details log and, unless nobody is there to read it, in a box. Uses $R6.
!macro SideDeckReport ENGLISH SPANISH
  !insertmacro SideDeckPickText $R6 "${ENGLISH}" "${SPANISH}"
  DetailPrint "$R6"
  ${If} $PassiveMode <> 1
    MessageBox MB_OK|MB_ICONEXCLAMATION "$R6" /SD IDOK
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREINSTALL
  Push $R6
  Push $R7
  Push $R8
  Call SideDeckCheckInstDir
  Pop $R6
  ${If} $R6 != 1
    !insertmacro SideDeckPickInstallDirReason $R7
    !insertmacro SideDeckPickText $R6 \
      "$R7$\r$\n$\r$\nChosen folder: $INSTDIR" \
      "$R7$\r$\n$\r$\nCarpeta elegida: $INSTDIR"
    ${If} ${Silent}
      !insertmacro WriteErrorToConsole "$R6"
    ${EndIf}
    MessageBox MB_OK|MB_ICONSTOP "$R6" /SD IDOK
    ; Leave no empty folder behind (RMDir only removes an empty one).
    SetOutPath "$TEMP"
    RMDir "$INSTDIR"
    Abort "$R6"
  ${EndIf}

  ; Earlier builds could install for one user. That copy is not touched: it lives in a folder
  ; the user can write to, so nothing in it may run elevated.
  ReadRegStr $R8 HKCU "${UNINSTKEY}" "UninstallString"
  ${If} $R8 != ""
    !insertmacro SideDeckReport \
      "An older SideDeck installed for your user only was found. After this installation, remove it from Windows Settings > Apps (keep its data) and turn $\"Start with Windows$\" on again." \
      "Hay un SideDeck anterior instalado solo para tu usuario. Al terminar, quítalo desde Configuración de Windows > Aplicaciones (conserva sus datos) y vuelve a activar $\"Iniciar con Windows$\"."
  ${EndIf}
  Pop $R8
  Pop $R7
  Pop $R6
!macroend

; Windows Firewall rules for Wi-Fi mode. These exact names identify our rules: only inbound rules
; with these names are ever deleted.
!define SIDEDECK_FW_TCP "SideDeck Wi-Fi panel (TCP)"
!define SIDEDECK_FW_UDP "SideDeck Wi-Fi discovery (UDP)"
; Must match DISCOVERY_PORT in src-tauri/src/config.rs.
!define SIDEDECK_FW_UDP_PORT "47131"
; The Wi-Fi TCP port is configurable (lanPort in config.json), so the TCP rule cannot name it. The
; app refuses ports below 1024, which makes this range the tightest one that never breaks.
!define SIDEDECK_FW_TCP_PORTS "1024-65535"

; netsh exits with 1 when there is nothing to delete, so the result is ignored.
!macro SideDeckDeleteFirewallRule NAME
  nsExec::Exec '"$SYSDIR\netsh.exe" advfirewall firewall delete rule name="${NAME}" dir=in'
  Pop $R8
!macroend

; Only the rule that allows the program of this installation.
!macro SideDeckDeleteOwnProgramRule NAME
  nsExec::Exec '"$SYSDIR\netsh.exe" advfirewall firewall delete rule name="${NAME}" dir=in program="$INSTDIR\${MAINBINARYNAME}.exe"'
  Pop $R8
!macroend

; Delete first so reinstalls and upgrades never duplicate the rule. A failure is reported in the
; details log and never aborts the installation.
!macro SideDeckAddFirewallRule NAME PROTOCOL PORTS
  !insertmacro SideDeckDeleteFirewallRule "${NAME}"
  nsExec::ExecToLog '"$SYSDIR\netsh.exe" advfirewall firewall add rule name="${NAME}" dir=in action=allow program="$INSTDIR\${MAINBINARYNAME}.exe" protocol=${PROTOCOL} localport=${PORTS} profile=private remoteip=localsubnet'
  Pop $R8
  ${If} $R8 != "0"
    !insertmacro SideDeckPickText $R7 \
      "Could not add the firewall rule ${NAME} (netsh: $R8). Windows will ask when Wi-Fi mode is turned on." \
      "No se pudo crear la regla de firewall ${NAME} (netsh: $R8). Windows preguntará al activar el modo Wi-Fi."
    DetailPrint "$R7"
  ${EndIf}
!macroend

; The licences and the module source that go with PawnIO and the service.
!macro SideDeckInstallNotices
  CreateDirectory "$INSTDIR\licenses\AMDFamily17"
  File "/oname=$INSTDIR\licenses\NOTICE.txt" "${TAURIDIR}\windows\licenses\NOTICE.txt"
  File "/oname=$INSTDIR\licenses\PawnIO-COPYING.txt" "${TAURIDIR}\windows\licenses\PawnIO-COPYING.txt"
  File "/oname=$INSTDIR\licenses\PawnPP-LICENSE.txt" "${TAURIDIR}\windows\licenses\PawnPP-LICENSE.txt"
  File "/oname=$INSTDIR\licenses\LGPL-2.1.txt" "${TAURIDIR}\windows\licenses\LGPL-2.1.txt"
  File "/oname=$INSTDIR\licenses\AMDFamily17\AMDFamily17.p" "${TAURIDIR}\sensors-service\module\AMDFamily17.p"
  File "/oname=$INSTDIR\licenses\AMDFamily17\README.md" "${TAURIDIR}\sensors-service\module\README.md"
  File "/oname=$INSTDIR\licenses\AMDFamily17\COPYING" "${TAURIDIR}\sensors-service\module\COPYING"
  CreateDirectory "$INSTDIR\licenses\IntelMSR"
  File "/oname=$INSTDIR\licenses\IntelMSR\IntelMSR.p" "${TAURIDIR}\sensors-service\module\IntelMSR.p"
  File "/oname=$INSTDIR\licenses\IntelMSR\README.md" "${TAURIDIR}\sensors-service\module\README.md"
  File "/oname=$INSTDIR\licenses\IntelMSR\COPYING" "${TAURIDIR}\sensors-service\module\COPYING"
!macroend

; Installs or replaces the service, then PawnIO. A failure never aborts the installation: the
; app works without either (in-game FPS even without PawnIO).
!macro SideDeckInstallSensors
  !if /FileExists "${SIDEDECK_EXTRAS}\PawnIO_setup.exe"
    CreateDirectory "$INSTDIR\pawnio"
    File "/oname=$INSTDIR\pawnio\PawnIO_setup.exe" "${SIDEDECK_EXTRAS}\PawnIO_setup.exe"
  !else
    !warning "PawnIO_setup.exe is not in bundle-extras: this installer will not include PawnIO"
  !endif

  ; The new service is staged under another name: the installed one may be running. It copies
  ; itself into place, and puts the old one back if the new one does not start.
  File "/oname=$INSTDIR\sidedeck-sensors-setup.exe" "${SIDEDECK_EXTRAS}\sidedeck-sensors.exe"
  nsExec::ExecToLog '"$INSTDIR\sidedeck-sensors-setup.exe" setup-install'
  Pop $R8
  Delete "$INSTDIR\sidedeck-sensors-setup.exe"

  ${If} $R8 == "0"
    nsExec::ExecToLog '"$INSTDIR\sidedeck-sensors.exe" setup-pawnio'
    Pop $R8
    ${If} $R8 == "3010"
      SetRebootFlag true
      !insertmacro SideDeckReport \
        "Restart Windows to finish installing PawnIO (CPU temperature and power)." \
        "Reinicia Windows para terminar de instalar PawnIO (temperatura y consumo de la CPU)."
    ${ElseIf} $R8 != "0"
      !insertmacro SideDeckReport \
        "PawnIO could not be installed ($R8). SideDeck works, without CPU temperature and power. You can retry from its status page." \
        "No se pudo instalar PawnIO ($R8). SideDeck funciona, sin temperatura ni consumo de la CPU. Puedes reintentarlo desde su página de estado."
    ${EndIf}
  ${ElseIf} $R8 == "2"
    !insertmacro SideDeckReport \
      "A service named SideDeckSensors that SideDeck did not create already exists. It was left as it is." \
      "Ya existe un servicio llamado SideDeckSensors que SideDeck no creó. Se ha dejado como está."
  ${Else}
    !insertmacro SideDeckReport \
      "The sensor service could not be installed ($R8, see the details). SideDeck works without it. Restart Windows and run this installer again." \
      "No se pudo instalar el servicio de sensores ($R8, ver los detalles). SideDeck funciona sin él. Reinicia Windows y ejecuta de nuevo este instalador."
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  Push $R6
  Push $R7
  Push $R8
  !insertmacro SideDeckAddFirewallRule "${SIDEDECK_FW_TCP}" TCP "${SIDEDECK_FW_TCP_PORTS}"
  !insertmacro SideDeckAddFirewallRule "${SIDEDECK_FW_UDP}" UDP "${SIDEDECK_FW_UDP_PORT}"
  !insertmacro SideDeckInstallNotices
  !insertmacro SideDeckInstallSensors
  Pop $R8
  Pop $R7
  Pop $R6
!macroend

; Stops and removes the service, then its files by name. PawnIO stays: other programs use it.
!macro SideDeckRemoveSensors
  StrCpy $R8 "0"
  ${If} ${FileExists} "$INSTDIR\sidedeck-sensors.exe"
    nsExec::ExecToLog '"$INSTDIR\sidedeck-sensors.exe" setup-remove'
    Pop $R8
  ${EndIf}
  ${If} $R8 == "0"
  ${OrIf} $R8 == "2"
    Delete "$INSTDIR\sidedeck-sensors.exe"
  ${Else}
    ; The service may still be registered: keep its exe so that it can be removed by hand.
    !insertmacro SideDeckReport \
      "The sensor service could not be removed ($R8). Its file was kept in $INSTDIR." \
      "No se pudo quitar el servicio de sensores ($R8). Su archivo se ha dejado en $INSTDIR."
  ${EndIf}
  Delete "$INSTDIR\sidedeck-sensors.old"
  Delete "$INSTDIR\sidedeck-sensors-setup.exe"
  Delete "$INSTDIR\pawnio\PawnIO_setup.exe"
  RMDir "$INSTDIR\pawnio"
  Delete "$INSTDIR\licenses\NOTICE.txt"
  Delete "$INSTDIR\licenses\PawnIO-COPYING.txt"
  Delete "$INSTDIR\licenses\PawnPP-LICENSE.txt"
  Delete "$INSTDIR\licenses\LGPL-2.1.txt"
  Delete "$INSTDIR\licenses\AMDFamily17\AMDFamily17.p"
  Delete "$INSTDIR\licenses\AMDFamily17\README.md"
  Delete "$INSTDIR\licenses\AMDFamily17\COPYING"
  RMDir "$INSTDIR\licenses\AMDFamily17"
  Delete "$INSTDIR\licenses\IntelMSR\IntelMSR.p"
  Delete "$INSTDIR\licenses\IntelMSR\README.md"
  Delete "$INSTDIR\licenses\IntelMSR\COPYING"
  RMDir "$INSTDIR\licenses\IntelMSR"
  RMDir "$INSTDIR\licenses"
  RMDir "$INSTDIR"
!macroend

; After the app's files are gone, not before: PREUNINSTALL runs ahead of the "app is running"
; prompt, and cancelling there would leave the app installed without its service and rules.
; The firewall program filter only matches this installation.
!macro NSIS_HOOK_POSTUNINSTALL
  ; An update keeps the service and the rules: the app stays installed.
  ${If} $UpdateMode <> 1
    Push $R6
    Push $R8
    !insertmacro SideDeckDeleteOwnProgramRule "${SIDEDECK_FW_TCP}"
    !insertmacro SideDeckDeleteOwnProgramRule "${SIDEDECK_FW_UDP}"
    !insertmacro SideDeckRemoveSensors
    Pop $R8
    Pop $R6
  ${EndIf}
!macroend
