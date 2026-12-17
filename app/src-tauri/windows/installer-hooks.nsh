; editStudio installer: after the files are in place, make the `editstudio`
; command usable by agents (user PATH + Claude Code skill); undo it on uninstall.
!macro NSIS_HOOK_POSTINSTALL
  nsExec::ExecToLog '"$INSTDIR\editstudio.exe" setup'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  nsExec::ExecToLog '"$INSTDIR\editstudio.exe" setup --remove'
!macroend
