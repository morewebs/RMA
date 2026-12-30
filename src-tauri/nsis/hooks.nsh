; Windows NSIS hooks for RMA / RMA Nightly:
; 1. Migrate pre-rebrand OpenRemote / OpenRemote Nightly installs in place
;    (shortcuts, autostart Run key, registry keys, and old install directory)
;    without touching user data in %APPDATA%\<id>, %LOCALAPPDATA%\<id>, or
;    %USERPROFILE%\.openremote.
; 2. Optional credential cleanup on interactive uninstall (skipped during
;    silent, passive, and update runs).

Var RmaLegacyInstallDir
Var RmaLegacyMainBinary
Var RmaLegacyMigrated
Var RmaLegacyHadStartMenu

!macro RMA_RESOLVE_LEGACY_PRODUCTNAME
  !ifdef RMA_LEGACY_PRODUCTNAME
    !undef RMA_LEGACY_PRODUCTNAME
  !endif
  !if "${PRODUCTNAME}" == "RMA"
    !define RMA_LEGACY_PRODUCTNAME "OpenRemote"
  !endif
  !if "${PRODUCTNAME}" == "RMA Nightly"
    !define RMA_LEGACY_PRODUCTNAME "OpenRemote Nightly"
  !endif
!macroend

!macro NSIS_HOOK_PREINSTALL
  ; A chat may still be running rma-cli. Windows lets a running program be
  ; moved but not written over, so the new one always has room.
  ${If} ${FileExists} "$INSTDIR\rma-cli.exe"
    Delete "$INSTDIR\rma-cli.old"
    Rename "$INSTDIR\rma-cli.exe" "$INSTDIR\rma-cli.old"
    Delete "$INSTDIR\rma-cli.old"
  ${EndIf}

  StrCpy $RmaLegacyInstallDir ""
  StrCpy $RmaLegacyMainBinary "${MAINBINARYNAME}.exe"
  StrCpy $RmaLegacyMigrated 0

  !insertmacro RMA_RESOLVE_LEGACY_PRODUCTNAME
  !ifdef RMA_LEGACY_PRODUCTNAME
    ; Locate a prior NSIS installation under the pre-rebrand product name.
    ReadRegStr $RmaLegacyInstallDir SHCTX "${MANUKEY}\${RMA_LEGACY_PRODUCTNAME}" ""
    ReadRegStr $R0 SHCTX "Software\Microsoft\Windows\CurrentVersion\Uninstall\${RMA_LEGACY_PRODUCTNAME}" "Publisher"

    ${If} $RmaLegacyInstallDir == ""
    ${AndIf} $R0 == "${MANUFACTURER}"
      ReadRegStr $R2 SHCTX "Software\Microsoft\Windows\CurrentVersion\Uninstall\${RMA_LEGACY_PRODUCTNAME}" "InstallLocation"
      ; Tauri's NSIS template quotes InstallLocation ("C:\...\OpenRemote").
      StrCpy $R3 $R2 1
      ${If} $R3 == '"'
        StrCpy $R2 $R2 "" 1
      ${EndIf}
      StrCpy $R3 $R2 1 -1
      ${If} $R3 == '"'
        StrCpy $R2 $R2 -1
      ${EndIf}
      StrCpy $RmaLegacyInstallDir $R2
    ${EndIf}

    ; Normalize any trailing backslash so shortcut target comparisons match.
    ${If} $RmaLegacyInstallDir != ""
      StrCpy $R3 $RmaLegacyInstallDir 1 -1
      ${If} $R3 == "\"
        StrCpy $RmaLegacyInstallDir $RmaLegacyInstallDir -1
      ${EndIf}
    ${EndIf}

    ReadRegStr $R2 SHCTX "Software\Microsoft\Windows\CurrentVersion\Uninstall\${RMA_LEGACY_PRODUCTNAME}" "MainBinaryName"
    ${If} $R2 != ""
      StrCpy $RmaLegacyMainBinary $R2
    ${EndIf}

    ; Only migrate when the legacy install is ours (never touch another publisher's entry).
    ${If} $RmaLegacyInstallDir != ""
      ${If} $R0 == "${MANUFACTURER}"
      ${OrIf} ${FileExists} "$RmaLegacyInstallDir\$RmaLegacyMainBinary"
        ${If} $R0 == ""
        ${OrIf} $R0 == "${MANUFACTURER}"
          StrCpy $RmaLegacyMigrated 1
          ; Shut down the legacy app/daemon if still running from the old folder.
          ${If} $RmaLegacyInstallDir != $INSTDIR
            ${If} ${FileExists} "$RmaLegacyInstallDir\$RmaLegacyMainBinary"
              !insertmacro CheckIfAppIsRunning "$RmaLegacyInstallDir\$RmaLegacyMainBinary" "${RMA_LEGACY_PRODUCTNAME}"
            ${EndIf}
            ${If} ${FileExists} "$RmaLegacyInstallDir\openremote-daemon.exe"
              !insertmacro CheckIfAppIsRunning "$RmaLegacyInstallDir\openremote-daemon.exe" "${RMA_LEGACY_PRODUCTNAME}"
            ${EndIf}
          ${EndIf}
        ${Else}
          StrCpy $RmaLegacyInstallDir ""
        ${EndIf}
      ${Else}
        StrCpy $RmaLegacyInstallDir ""
      ${EndIf}
    ${EndIf}
    !undef RMA_LEGACY_PRODUCTNAME
  !endif
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro RMA_RESOLVE_LEGACY_PRODUCTNAME
  !ifdef RMA_LEGACY_PRODUCTNAME
    ${If} $RmaLegacyMigrated = 1
      ; Replace legacy Start Menu shortcuts pointing at the old install.
      StrCpy $RmaLegacyHadStartMenu 0
      ${If} ${FileExists} "$SMPROGRAMS\${RMA_LEGACY_PRODUCTNAME}.lnk"
        !insertmacro IsShortcutTarget "$SMPROGRAMS\${RMA_LEGACY_PRODUCTNAME}.lnk" "$RmaLegacyInstallDir\$RmaLegacyMainBinary"
        Pop $0
        ${If} $0 = 1
          StrCpy $RmaLegacyHadStartMenu 1
          !insertmacro UnpinShortcut "$SMPROGRAMS\${RMA_LEGACY_PRODUCTNAME}.lnk"
          Delete "$SMPROGRAMS\${RMA_LEGACY_PRODUCTNAME}.lnk"
        ${EndIf}
      ${EndIf}
      ${If} ${FileExists} "$SMPROGRAMS\${RMA_LEGACY_PRODUCTNAME}\${RMA_LEGACY_PRODUCTNAME}.lnk"
        !insertmacro IsShortcutTarget "$SMPROGRAMS\${RMA_LEGACY_PRODUCTNAME}\${RMA_LEGACY_PRODUCTNAME}.lnk" "$RmaLegacyInstallDir\$RmaLegacyMainBinary"
        Pop $0
        ${If} $0 = 1
          StrCpy $RmaLegacyHadStartMenu 1
          !insertmacro UnpinShortcut "$SMPROGRAMS\${RMA_LEGACY_PRODUCTNAME}\${RMA_LEGACY_PRODUCTNAME}.lnk"
          Delete "$SMPROGRAMS\${RMA_LEGACY_PRODUCTNAME}\${RMA_LEGACY_PRODUCTNAME}.lnk"
          RMDir "$SMPROGRAMS\${RMA_LEGACY_PRODUCTNAME}"
        ${EndIf}
      ${EndIf}

      ; Tauri's CreateOrUpdateStartMenuShortcut skips creating shortcuts during
      ; in-app updates (/UPDATE). Create the new branded shortcut when replacing
      ; a legacy one so Start Menu shows RMA instead of disappearing.
      ${If} $RmaLegacyHadStartMenu = 1
      ${AndIf} $NoShortcutMode <> 1
      ${AndIfNot} ${FileExists} "$SMPROGRAMS\${PRODUCTNAME}.lnk"
        CreateShortcut "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
        !insertmacro SetLnkAppUserModelId "$SMPROGRAMS\${PRODUCTNAME}.lnk"
      ${EndIf}

      ; Replace legacy Desktop shortcut if one pointed at the old install.
      ${If} ${FileExists} "$DESKTOP\${RMA_LEGACY_PRODUCTNAME}.lnk"
        !insertmacro IsShortcutTarget "$DESKTOP\${RMA_LEGACY_PRODUCTNAME}.lnk" "$RmaLegacyInstallDir\$RmaLegacyMainBinary"
        Pop $0
        ${If} $0 = 1
          !insertmacro UnpinShortcut "$DESKTOP\${RMA_LEGACY_PRODUCTNAME}.lnk"
          Delete "$DESKTOP\${RMA_LEGACY_PRODUCTNAME}.lnk"
          ${If} $NoShortcutMode <> 1
          ${AndIfNot} ${FileExists} "$DESKTOP\${PRODUCTNAME}.lnk"
            CreateShortcut "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
            !insertmacro SetLnkAppUserModelId "$DESKTOP\${PRODUCTNAME}.lnk"
          ${EndIf}
        ${EndIf}
      ${EndIf}

      ; Migrate Launch-at-login (autostart) registry entry if enabled.
      ReadRegStr $R0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${RMA_LEGACY_PRODUCTNAME}"
      ${If} $R0 != ""
        WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${PRODUCTNAME}" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\""
        DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${RMA_LEGACY_PRODUCTNAME}"
        DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" "${RMA_LEGACY_PRODUCTNAME}"
      ${EndIf}

      ; Remove legacy Add/Remove Programs and install-dir registry keys.
      DeleteRegKey SHCTX "Software\Microsoft\Windows\CurrentVersion\Uninstall\${RMA_LEGACY_PRODUCTNAME}"
      DeleteRegKey SHCTX "${MANUKEY}\${RMA_LEGACY_PRODUCTNAME}"
      DeleteRegKey HKCU "${MANUKEY}\${RMA_LEGACY_PRODUCTNAME}"

      ; Remove legacy binaries/resources and empty directory when the install
      ; folder changed. RMDir without /r never deletes non-empty user folders.
      ${If} $RmaLegacyInstallDir != ""
      ${AndIf} $RmaLegacyInstallDir != $INSTDIR
        Delete /REBOOTOK "$RmaLegacyInstallDir\$RmaLegacyMainBinary"
        Delete /REBOOTOK "$RmaLegacyInstallDir\${MAINBINARYNAME}.exe"
        Delete /REBOOTOK "$RmaLegacyInstallDir\openremote-daemon.exe"
        Delete /REBOOTOK "$RmaLegacyInstallDir\_up_\LICENSE"
        Delete /REBOOTOK "$RmaLegacyInstallDir\_up_\THIRD-PARTY_NOTICES.md"
        Delete /REBOOTOK "$RmaLegacyInstallDir\LICENSE"
        Delete /REBOOTOK "$RmaLegacyInstallDir\THIRD-PARTY_NOTICES.md"
        Delete /REBOOTOK "$RmaLegacyInstallDir\uninstall.exe"
        RMDir /REBOOTOK "$RmaLegacyInstallDir\_up_"
        RMDir /REBOOTOK "$RmaLegacyInstallDir"
      ${EndIf}
    ${EndIf}
    !undef RMA_LEGACY_PRODUCTNAME
  !endif
!macroend

; Optional credential cleanup on Windows NSIS uninstall.
; Local chat history in %USERPROFILE%\.openremote stays untouched; only Cloud
; credentials and the daemon bearer token are removed if the user opts in.
!macro NSIS_HOOK_POSTUNINSTALL
  IfSilent skip_cred_cleanup
  ${If} $UpdateMode = 1
  ${OrIf} $PassiveMode = 1
    Goto skip_cred_cleanup
  ${EndIf}
  IfFileExists "$PROFILE\.openremote\cloud\credentials.json" ask_cred_cleanup
  IfFileExists "$PROFILE\.openremote\token" ask_cred_cleanup
  Goto skip_cred_cleanup

  ask_cred_cleanup:
    MessageBox MB_YESNO|MB_ICONQUESTION \
      "Remove your local RMA Cloud sign-in credentials and daemon token? Your local chats will stay intact." \
      IDNO skip_cred_cleanup
    Delete "$PROFILE\.openremote\cloud\credentials.json"
    Delete "$PROFILE\.openremote\token"
    Delete "$PROFILE\.openremote\mcp-port"

  skip_cred_cleanup:
!macroend
