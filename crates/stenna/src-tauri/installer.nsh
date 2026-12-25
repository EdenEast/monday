; Additions to Tauri's Windows installer. See "Deployment (Windows)" in
; docs/dev/ARCHITECTURE.md.

; Tauri's default install path differs from the data folder only in case.
; Keep the program in the per-user programs folder. The case-insensitive
; comparison also protects a data folder picked by hand.
!macro KEEP_OUT_OF_DATA_FOLDER
  ${If} $INSTDIR == "$LOCALAPPDATA\stenna"
    StrCpy $INSTDIR "$LOCALAPPDATA\Programs\Stenna"
  ${EndIf}
!macroend

; Before the first page, so the folder page shows the right default.
!define MUI_CUSTOMFUNCTION_GUIINIT KeepOutOfDataFolder
Function KeepOutOfDataFolder
  !insertmacro KEEP_OUT_OF_DATA_FOLDER
FunctionEnd

; Again before copying files: a silent install shows no pages.
!macro NSIS_HOOK_PREINSTALL
  !insertmacro KEEP_OUT_OF_DATA_FOLDER
  SetOutPath $INSTDIR
!macroend

; Tauri's "Delete the application data" checkbox clears only the web view's
; own folder, so say what it does and that meetings stay. The page shows three
; lines at most.
!define MUI_UNCONFIRMPAGE_TEXT_TOP "Your meetings and models stay in $LOCALAPPDATA\stenna. Deleting the application data below only clears the window layout and any unsaved new meeting draft."
