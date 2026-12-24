; The rule for the install folder, shared by the directory page and the installation itself
; (see hooks.nsh). It only reads $INSTDIR and $PROGRAMFILES64.

!include LogicLib.nsh

; Pushes 1 if $INSTDIR is a folder inside Program Files, 0 otherwise. Registers are preserved.
Function SideDeckCheckInstDir
  Push $0
  Push $1
  Push $2
  Push $3
  ; The full path (no ".."). The Win32 call, unlike the NSIS GetFullPathName instruction, also
  ; works for folders that do not exist yet. The path goes through a register so that nothing
  ; in it is read as part of the System::Call syntax.
  StrCpy $1 ""
  StrCpy $2 "$INSTDIR"
  System::Call 'kernel32::GetFullPathName(t r2, i ${NSIS_MAX_STRLEN}, t .r1, p 0) i .r0'
  ${If} $0 <= 0
  ${OrIf} $0 >= ${NSIS_MAX_STRLEN}
    StrCpy $1 ""
  ${EndIf}
  ; It has to start with Program Files and name something inside it.
  StrLen $2 "$PROGRAMFILES64\"
  StrCpy $3 "$1" 1 $2
  StrCpy $1 "$1\" $2
  StrCpy $0 "0"
  ${If} $1 == "$PROGRAMFILES64\"
  ${AndIf} $3 != ""
    StrCpy $0 "1"
  ${EndIf}
  Pop $3
  Pop $2
  Pop $1
  Exch $0
FunctionEnd
