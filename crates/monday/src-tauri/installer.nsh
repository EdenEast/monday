; Additions to Tauri's Windows installer. See "Deployment (Windows)" in
; docs/dev/ARCHITECTURE.md.

; Tauri installs to %LOCALAPPDATA%\Monday by default, which is where Monday
; keeps meetings and models. The program goes in the usual per-user programs
; folder instead, even if the data folder is picked by hand.
!macro KEEP_OUT_OF_DATA_FOLDER
  ${If} $INSTDIR == "$LOCALAPPDATA\Monday"
    StrCpy $INSTDIR "$LOCALAPPDATA\Programs\Monday"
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
!define MUI_UNCONFIRMPAGE_TEXT_TOP "Your meetings and models stay in $LOCALAPPDATA\Monday. Deleting the application data below only clears the window layout and any unsaved new meeting draft."
