; SideDeck NSIS installer hooks (see bundle.windows.nsis.installerHooks).
;
; - NSIS_HOOK_PREINSTALL: refuses to "install" into a folder the installer cannot write to
;   (it used to look successful while copying nothing). Interactive runs get a clear error;
;   silent/passive/update runs relaunch themselves elevated instead.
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
