; NSIS hooks for the launcher's installer (bundle.windows.nsis.installerHooks).
;
; The full installer carries Microsoft's fixed-version WebView2 runtime in
; $INSTDIR\Microsoft.WebView2.FixedVersionRuntime.<version>.x64 (docs/WEBVIEW2.md).
; Updates use a small setup without it, whose uninstaller doesn't know those
; files, so a real uninstall (not the in-place /UPDATE run) removes every such
; folder here, and then the install folder if that left it empty.

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    FindFirst $R8 $R9 "$INSTDIR\Microsoft.WebView2.FixedVersionRuntime.*"
    ${DoWhile} $R9 != ""
      RMDir /r /REBOOTOK "$INSTDIR\$R9"
      FindNext $R8 $R9
    ${Loop}
    FindClose $R8
    RMDir "$INSTDIR"
  ${EndIf}
!macroend
