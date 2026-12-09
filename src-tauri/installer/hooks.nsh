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

; A launcher still running from the install folder (0.2.18).
;
; Tauri's template then checks with Windows Restart Manager whether
; zirtola-launcher.exe is in use and, if Restart Manager can't end the process,
; stops with "Failed to kill Zirtola Launcher. Please close it first then try
; again" (players hit it after 0.2.17 went live, in updates and in the
; uninstaller). Restart Manager can't end a launcher that runs as administrator
; when the setup doesn't, nor one that is stuck part-way through closing. So
; before that check:
;   1. an update waits up to 15 s for the old launcher, which closes itself for it;
;   2. what is left is ended: zirtola-launcher.exe and the WebView2 processes
;      from this folder (installer/end-launcher.ps1: Stop-Process, then
;      taskkill /T /F), after asking first when the player started this by hand;
;   3. still there (elevated): those process ids are ended with administrator
;      rights (one Windows prompt, waited for at most 60 s), unless silent;
;   4. still there (stuck): the exe is renamed aside, which Windows allows for a
;      running exe, and deleted at the next restart (with administrator rights) or
;      by the next update/uninstall. The check then passes and
;      the new exe (or the uninstall) goes ahead.
; Only processes whose exe is inside $INSTDIR are touched.

; (__FILEDIR__ is this folder only while this file is being included)
!define ZL_HOOKS_DIR "${__FILEDIR__}"

!macro ZL_RUN_END_LAUNCHER wait kill
  nsExec::ExecToLog '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\end-launcher.ps1" -Dir "$INSTDIR" -WaitSec ${wait} ${kill}'
  Pop $R4 ; launcher processes still running from $INSTDIR ("error" if PowerShell didn't run)
!macroend

!macro ZL_END_RUNNING_LAUNCHER
  ; Old exes renamed aside by an earlier run (step 4): Delete /REBOOTOK needs administrator rights, so
  ; without them they stay; remove the ones no longer running now.
  FindFirst $R8 $R9 "$INSTDIR\${MAINBINARYNAME}.exe.old-*"
  ${DoWhile} $R9 != ""
    Delete "$INSTDIR\$R9"
    FindNext $R8 $R9
  ${Loop}
  FindClose $R8
  ${If} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
    InitPluginsDir
    File "/oname=$PLUGINSDIR\end-launcher.ps1" "${ZL_HOOKS_DIR}\end-launcher.ps1"
    !insertmacro ZL_RUN_END_LAUNCHER 0 ""
    ${If} $R4 != 0
    ${AndIf} $R4 != "error"
      ${If} $UpdateMode = 1
        DetailPrint "Waiting for the Zirtola Launcher to close..."
        !insertmacro ZL_RUN_END_LAUNCHER 15 "-Kill"
      ${Else}
        ${IfNot} ${Silent}
        ${AndIf} $PassiveMode <> 1
          MessageBox MB_OKCANCEL|MB_ICONINFORMATION "The Zirtola Launcher is running. Click OK to close it and continue." IDOK zl_end_ok
          Abort "The Zirtola Launcher is still running. Close it, then try again."
          zl_end_ok:
        ${EndIf}
        !insertmacro ZL_RUN_END_LAUNCHER 0 "-Kill"
      ${EndIf}
      ${If} $R4 != 0
      ${AndIf} $R4 != "error"
      ${AndIfNot} ${Silent}
        ; (0.2.19: the prompt comes from a separate process and is waited for at most 60 s, so a prompt
        ; nobody answers can't hold the setup; 0.2.18's ExecShellWait waited for it forever)
        DetailPrint "The Zirtola Launcher runs as administrator: asking Windows to close it..."
        !insertmacro ZL_RUN_END_LAUNCHER 0 "-Elevate -ElevateWaitSec 60"
      ${EndIf}
      ${If} $R4 != 0
      ${AndIf} $R4 != "error"
        ; stuck closing: move the exe out of the way, delete it at the next restart
        System::Call 'kernel32::GetTickCount()i.r4'
        ClearErrors
        Rename "$INSTDIR\${MAINBINARYNAME}.exe" "$INSTDIR\${MAINBINARYNAME}.exe.old-$4"
        ${IfNot} ${Errors}
          Delete /REBOOTOK "$INSTDIR\${MAINBINARYNAME}.exe.old-$4"
          DetailPrint "An old Zirtola Launcher process would not close; its file is removed at the next update or restart."
        ${EndIf}
      ${EndIf}
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro ZL_END_RUNNING_LAUNCHER
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro ZL_END_RUNNING_LAUNCHER
!macroend
