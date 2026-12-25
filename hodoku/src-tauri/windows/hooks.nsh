; Hodoku NSIS installer hooks: removes this copy's right-click context menu entries on uninstall
; (but keeps them during updates so the updated app re-registers cleanly on launch).
!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --remove-handlers'
  ${EndIf}
!macroend
