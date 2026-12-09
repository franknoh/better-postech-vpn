; NSIS installer hooks for Better POSTECH VPN.
;
; The privileged network service runs this app's bundled `pvpn.exe`, so while
; the service is running that file is locked and an upgrade cannot replace it.
; Stop (and on uninstall, remove) the service around install so the executable
; is free to be written. The app re-installs and starts the service on launch.

!macro NSIS_HOOK_PREINSTALL
  DetailPrint "Stopping the Better POSTECH VPN service..."
  nsExec::Exec 'net stop BetterPOSTECHVPN'
  Pop $0
!macroend

!macro NSIS_HOOK_POSTINSTALL
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  DetailPrint "Removing the Better POSTECH VPN service..."
  nsExec::Exec 'net stop BetterPOSTECHVPN'
  Pop $0
  nsExec::Exec 'sc delete BetterPOSTECHVPN'
  Pop $0
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
!macroend
