; Pingilot NSIS hooks (see docs/plans/M5.md, M5-5).
;
; The stock Tauri uninstaller already shows a "Delete the application data"
; checkbox and only removes %APPDATA%\<identifier> and %LOCALAPPDATA%\<identifier>
; (config, WebView2 profiles) when it is ticked. These hooks clean up the two
; registry entries the app writes at runtime, which the checkbox does not cover.

!macro NSIS_HOOK_PREINSTALL
!macroend

!macro NSIS_HOOK_POSTINSTALL
!macroend

!macro NSIS_HOOK_PREUNINSTALL
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; "Start with Windows" writes this Run value (pingilot_core::autostart), and the
  ; StartupApproved value Task Manager's Startup tab reads. Remove both.
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${PRODUCTNAME}"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" "${PRODUCTNAME}"
  ; Dev-build fallback AUMID registration (see notify::ensure_aumid_registered).
  DeleteRegKey HKCU "Software\Classes\AppUserModelId\${BUNDLEID}"
!macroend
