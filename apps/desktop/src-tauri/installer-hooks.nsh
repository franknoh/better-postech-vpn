; NSIS installer hooks for Better POSTECH VPN.
;
; The privileged network service runs this app's bundled `pvpn.exe`, so while
; the service is running that file is locked and an upgrade cannot replace it.
; A graceful `net stop` can be slow (it tears down the tunnel), long enough
; that the installer times out and leaves the old binary in place. So stop the
; service best-effort, then force-kill the process to guarantee the file is
; unlocked before files are written. The app re-installs and starts the
; service on launch.

!macro NSIS_HOOK_PREINSTALL
  DetailPrint "Stopping the Better POSTECH VPN service..."
  nsExec::Exec 'net stop BetterPOSTECHVPN'
  Pop $0
  nsExec::Exec 'taskkill /F /IM pvpn.exe /T'
  Pop $0
!macroend

!macro NSIS_HOOK_POSTINSTALL
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  DetailPrint "Removing the Better POSTECH VPN service..."
  nsExec::Exec 'net stop BetterPOSTECHVPN'
  Pop $0
  nsExec::Exec 'taskkill /F /IM pvpn.exe /T'
  Pop $0
  nsExec::Exec 'sc delete BetterPOSTECHVPN'
  Pop $0
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Written by the service at startup (OpenConnect's cscript shim).
  Delete "$INSTDIR\pvpn-hook.js"
  RMDir "$INSTDIR"
!macroend
