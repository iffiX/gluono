; The hooks of the Windows installer. The service runs gluono.exe from the
; install folder, and Windows refuses to replace or delete a running
; program's file. The install and the uninstall stop that process first.
; The folder reaches PowerShell through the environment, so no character of
; it is read as code. The installer is a 32-bit process, and a 32-bit
; PowerShell reads no path of a 64-bit process from Get-Process; the
; process list comes from Win32_Process.

!macro GLUONO_STOP_SERVICE
  System::Call 'Kernel32::SetEnvironmentVariable(t "GLUONO_INSTALL_FOLDER", t "$INSTDIR")i'
  nsExec::Exec `powershell.exe -NoProfile -NonInteractive -Command "$$program = Join-Path $$env:GLUONO_INSTALL_FOLDER 'gluono.exe'; $$running = @(Get-CimInstance Win32_Process -Filter \"Name='gluono.exe'\" | Where-Object { $$_.ExecutablePath -eq $$program } | ForEach-Object { $$_.ProcessId }); foreach ($$id in $$running) { Stop-Process -Id $$id -Force; Wait-Process -Id $$id -Timeout 10 -ErrorAction SilentlyContinue }"`
  Pop $0
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro GLUONO_STOP_SERVICE
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro GLUONO_STOP_SERVICE
!macroend
