; The hooks of the Windows installer. The service runs gluono.exe from the
; install folder, and Windows refuses to replace or delete a running
; program's file: a silent install then leaves the old file in place and
; exits 0. The install and the uninstall stop gluono_gui.exe, then
; gluono.exe, and look again until neither runs. The folder reaches
; PowerShell through the environment, so no character of it is read as
; code. The installer is a 32-bit process, and a 32-bit PowerShell reads no
; path of a 64-bit process from Get-Process; the process list comes from
; Win32_Process.

!macro GLUONO_STOP_SERVICE
  System::Call 'Kernel32::SetEnvironmentVariable(t "GLUONO_INSTALL_FOLDER", t "$INSTDIR")i'
  nsExec::Exec `powershell.exe -NoProfile -NonInteractive -Command "$$names = @('gluono_gui.exe', 'gluono.exe'); $$programs = @($$names | ForEach-Object { Join-Path $$env:GLUONO_INSTALL_FOLDER $$_ }); for ($$try = 0; $$try -lt 20; $$try++) { $$running = @(Get-CimInstance Win32_Process | Where-Object { $$programs -contains $$_.ExecutablePath } | Sort-Object { $$names.IndexOf($$_.Name) }); if ($$running.Count -eq 0) { break }; foreach ($$process in $$running) { Stop-Process -Id $$process.ProcessId -Force -ErrorAction SilentlyContinue; Wait-Process -Id $$process.ProcessId -Timeout 10 -ErrorAction SilentlyContinue } }"`
  Pop $0
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro GLUONO_STOP_SERVICE
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro GLUONO_STOP_SERVICE
!macroend
