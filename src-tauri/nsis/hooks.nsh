!macro NSIS_HOOK_POSTUNINSTALL
  ; Tauri creates $INSTDIR\uninstall.exe after every successful installation.
  ; Remove any leftover files only after that uninstaller has finished.
  SetOutPath "$TEMP"
  RMDir /r /REBOOTOK "$INSTDIR"
!macroend
