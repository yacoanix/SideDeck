; SideDeck NSIS installer hooks (see bundle.windows.nsis.installerHooks).
;
; - NSIS_HOOK_PREINSTALL: refuses to "install" into a folder the installer cannot write to
;   (it used to look successful while copying nothing). Interactive runs get a clear error;
;   silent/passive/update runs relaunch themselves elevated instead.
;
; - NSIS_HOOK_POSTINSTALL / NSIS_HOOK_POSTUNINSTALL: add and remove the Windows Firewall rules
;   of Wi-Fi mode (only per-machine installs get them, see docs/architecture.md).
;
; Language is chosen at runtime ($LANGUAGE 1034 = Spanish, anything else = English), because
; the hooks are included before the language files are loaded.

!macro SideDeckPickText OUTVAR ENGLISH SPANISH
  ${If} $LANGUAGE = 1034
    StrCpy ${OUTVAR} "${SPANISH}"
  ${Else}
    StrCpy ${OUTVAR} "${ENGLISH}"
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREINSTALL
  ; Write test: create the folder and a temporary file in it.
  CreateDirectory "$INSTDIR"
  ClearErrors
  FileOpen $R8 "$INSTDIR\.sidedeck-write-test" w
  ${If} ${Errors}
    StrCpy $R8 "unwritable"
  ${Else}
    FileClose $R8
    Delete "$INSTDIR\.sidedeck-write-test"
    StrCpy $R8 ""
  ${EndIf}

  ${If} $R8 == "unwritable"
    ${GetParameters} $R9
    ClearErrors
    ${GetOptions} $R9 "/ELEVATED" $R7
    ${If} ${Errors}
      StrCpy $R7 "no"
    ${Else}
      StrCpy $R7 "yes"
    ${EndIf}

    ${If} $R7 == "no"
      ${If} ${Silent}
      ${OrIf} $PassiveMode = 1
      ${OrIf} $UpdateMode = 1
        ClearErrors
        ExecShell "runas" "$EXEPATH" '$R9 /ELEVATED /D=$INSTDIR'
        ${IfNot} ${Errors}
          Quit
        ${EndIf}
      ${EndIf}
    ${EndIf}

    !insertmacro SideDeckPickText $R6 \
      "SideDeck cannot write to:$\r$\n$INSTDIR$\r$\n$\r$\nThis folder needs administrator rights. Run the installer again and choose $\"All users$\" (it will ask for permission), or pick a folder you own." \
      "SideDeck no puede escribir en:$\r$\n$INSTDIR$\r$\n$\r$\nEsta carpeta requiere permisos de administrador. Ejecuta el instalador de nuevo y elige $\"Todos los usuarios$\" (pedirá permiso), o elige una carpeta propia."
    ${If} ${Silent}
      !insertmacro WriteErrorToConsole "$R6"
    ${EndIf}
    MessageBox MB_OK|MB_ICONSTOP "$R6" /SD IDOK
    Abort "$R6"
  ${EndIf}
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

; OUTVAR = "yes" only for an elevated, per-machine install. A per-user install gets no rules
; even if elevated: they would allow a program that the user (and anything running as them) can
; replace.
!macro SideDeckCanManageFirewall OUTVAR
  StrCpy ${OUTVAR} "no"
  ${If} $MultiUser.InstallMode == "AllUsers"
    UserInfo::GetAccountType
    Pop ${OUTVAR}
    ${If} ${OUTVAR} == "Admin"
      StrCpy ${OUTVAR} "yes"
    ${Else}
      StrCpy ${OUTVAR} "no"
    ${EndIf}
  ${EndIf}
!macroend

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

!macro NSIS_HOOK_POSTINSTALL
  Push $R7
  Push $R8
  !insertmacro SideDeckCanManageFirewall $R8
  ${If} $R8 == "yes"
    !insertmacro SideDeckAddFirewallRule "${SIDEDECK_FW_TCP}" TCP "${SIDEDECK_FW_TCP_PORTS}"
    !insertmacro SideDeckAddFirewallRule "${SIDEDECK_FW_UDP}" UDP "${SIDEDECK_FW_UDP_PORT}"
  ${Else}
    !insertmacro SideDeckPickText $R7 \
      "Per-user installation: no firewall rules added. Windows will ask when Wi-Fi mode is turned on." \
      "Instalación para un solo usuario: no se crean reglas de firewall. Windows preguntará al activar el modo Wi-Fi."
    DetailPrint "$R7"
  ${EndIf}
  Pop $R8
  Pop $R7
!macroend

; After the files are gone, not before: PREUNINSTALL runs ahead of the "app is running" prompt,
; and cancelling there would leave the app installed without its rules.
; Elevation is enough here (no install mode check, which the uninstaller can get wrong when the
; user also has a per-user install): the program filter only matches this installation.
!macro NSIS_HOOK_POSTUNINSTALL
  ; An update keeps the rules: the app stays installed.
  ${If} $UpdateMode <> 1
    Push $R8
    UserInfo::GetAccountType
    Pop $R8
    ${If} $R8 == "Admin"
      !insertmacro SideDeckDeleteOwnProgramRule "${SIDEDECK_FW_TCP}"
      !insertmacro SideDeckDeleteOwnProgramRule "${SIDEDECK_FW_UDP}"
    ${EndIf}
    Pop $R8
  ${EndIf}
!macroend
