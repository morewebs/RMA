; Optional credential cleanup on Windows NSIS uninstall.
; Local chat history in %USERPROFILE%\.openremote stays untouched; only Cloud
; credentials and the daemon bearer token are removed if the user opts in.
!macro NSIS_HOOK_POSTUNINSTALL
  IfSilent skip_cred_cleanup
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
