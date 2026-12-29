; Rivet's own look for the installer and uninstaller: one black window, with the
; rivet on the left and the page on the right. Everything you can press is a
; real Windows button, so the keyboard and screen readers work.
; Pictures come from scripts/installer-art.mjs. Sizes are for a 96 DPI screen.

Var LookDpi
Var LookGdi
Var LookFile
Var LookW
Var LookH
Var LookBitmap
Var LookArt       ; the picture on the left
Var LookMain      ; the big button, which is the installer's own Next button
Var LookButton    ; which picture the big button shows
Var LookHover
Var LookFrame
Var LookTitleFont
Var LookFont
Var LookSmallFont
Var LookPath      ; text control with the folder
Var LookCheck     ; check box on the first page
Var LookChecked
Var LookOpen      ; open Rivet when done
Var LookState     ; new, update, again or older

!define INK 0xF7F7F7
!define SOFT 0xA2A2A8
!define BACK 0x000000

!macro LookScale value out
  IntOp ${out} ${value} * $LookDpi
  IntOp ${out} ${out} / 96
!macroend

; Puts a control in its place, scaled to the screen.
!macro LookPlace hwnd x y w h
  !insertmacro LookScale ${x} $R6
  !insertmacro LookScale ${y} $R7
  !insertmacro LookScale ${w} $R8
  !insertmacro LookScale ${h} $R9
  System::Call 'user32::SetWindowPos(p ${hwnd}, p 0, i R6, i R7, i R8, i R9, i 0x34)'
!macroend
!define LookPlace "!insertmacro LookPlace"

!macro LookText out text font color x y w h
  ${NSD_CreateLabel} 0 0 1 1 "${text}"
  Pop ${out}
  SendMessage ${out} ${WM_SETFONT} ${font} 0
  SetCtlColors ${out} ${color} ${BACK}
  ${LookPlace} ${out} ${x} ${y} ${w} ${h}
!macroend
!define LookText "!insertmacro LookText"

!macro LookLink out text click x y w h
  ${NSD_CreateLink} 0 0 1 1 "${text}"
  Pop ${out}
  SendMessage ${out} ${WM_SETFONT} $LookFont 0
  SetCtlColors ${out} 0xFF7461 ${BACK}
  ${NSD_OnClick} ${out} ${click}
  ${LookPlace} ${out} ${x} ${y} ${w} ${h}
!macroend
!define LookLink "!insertmacro LookLink"

; Loads a picture at the size the screen needs.
!macro LookPicture un file w h
  StrCpy $LookFile "${file}"
  !insertmacro LookScale ${w} $LookW
  !insertmacro LookScale ${h} $LookH
  Call ${un}LookPicture
!macroend

; Turns a button into its picture. Windows draws an edge around it, so the button
; is four pixels bigger than the picture on each side and that part is cut off.
!macro LookPictureButton hwnd x y w h
  System::Call 'uxtheme::SetWindowTheme(p ${hwnd}, w " ", w " ")'
  System::Call 'user32::GetWindowLongW(p ${hwnd}, i -16) i .R6'
  IntOp $R6 $R6 | 0x4008080 ; BS_BITMAP, BS_FLAT and WS_CLIPSIBLINGS
  System::Call 'user32::SetWindowLongW(p ${hwnd}, i -16, i R6)'
  !insertmacro LookScale ${x} $R6
  !insertmacro LookScale ${y} $R7
  !insertmacro LookScale ${w} $R8
  !insertmacro LookScale ${h} $R9
  IntOp $R6 $R6 - 4
  IntOp $R7 $R7 - 4
  IntOp $R8 $R8 + 8
  IntOp $R9 $R9 + 8
  System::Call 'user32::SetWindowPos(p ${hwnd}, p 0, i R6, i R7, i R8, i R9, i 0x34)'
  IntOp $R8 $R8 - 4
  IntOp $R9 $R9 - 4
  System::Call 'gdi32::CreateRectRgn(i 4, i 4, i R8, i R9) p .R6'
  System::Call 'user32::SetWindowRgn(p ${hwnd}, p R6, i 1)'
  System::Call 'user32::GetParent(p ${hwnd}) p .R6'
  System::Call 'user32::InvalidateRect(p R6, p 0, i 1)' ; wipes the edge drawn before it was cut off
!macroend

!macro LookSetPicture hwnd message
  SendMessage ${hwnd} ${message} 0 $LookBitmap $R6
  ${If} $R6 P<> 0
    System::Call 'gdi32::DeleteObject(p R6)'
  ${EndIf}
!macroend

!macro LookFunctions un
Function ${un}LookPicture
  System::Call 'gdiplus::GdipCreateBitmapFromFile(w "$PLUGINSDIR\$LookFile.png", *p .R0)'
  System::Call 'gdiplus::GdipCreateBitmapFromScan0(i $LookW, i $LookH, i 0, i 0x26200A, p 0, *p .R1)'
  System::Call 'gdiplus::GdipGetImageGraphicsContext(p R1, *p .R2)'
  System::Call 'gdiplus::GdipSetInterpolationMode(p R2, i 7)'
  System::Call 'gdiplus::GdipSetPixelOffsetMode(p R2, i 2)'
  IntOp $R4 $LookW + 2 ; a little over the edge, or the edge gets blurred
  IntOp $R5 $LookH + 2
  System::Call 'gdiplus::GdipDrawImageRectI(p R2, p R0, i -1, i -1, i R4, i R5)'
  System::Call 'gdiplus::GdipCreateHBITMAPFromBitmap(p R1, *p .R3, i 0xFF000000)'
  System::Call 'gdiplus::GdipDeleteGraphics(p R2)'
  System::Call 'gdiplus::GdipDisposeImage(p R1)'
  System::Call 'gdiplus::GdipDisposeImage(p R0)'
  StrCpy $LookBitmap $R3
FunctionEnd

; Runs once, before the first page.
Function ${un}LookInit
  InitPluginsDir
  File "/oname=$PLUGINSDIR\text.ttf" "${TAURIDIR}\windows\fonts\text.ttf"
  File "/oname=$PLUGINSDIR\title.ttf" "${TAURIDIR}\windows\fonts\title.ttf"
  File "/oname=$PLUGINSDIR\start.png" "${TAURIDIR}\windows\art\start.png"
  File "/oname=$PLUGINSDIR\busy.png" "${TAURIDIR}\windows\art\busy.png"
  File "/oname=$PLUGINSDIR\close.png" "${TAURIDIR}\windows\art\close.png"
  File "/oname=$PLUGINSDIR\close-on.png" "${TAURIDIR}\windows\art\close-on.png"
  File "/oname=$PLUGINSDIR\check.png" "${TAURIDIR}\windows\art\check.png"
  File "/oname=$PLUGINSDIR\check-off.png" "${TAURIDIR}\windows\art\check-off.png"
  !if "${un}" == ""
    File "/oname=$PLUGINSDIR\install.png" "${TAURIDIR}\windows\art\install.png"
    File "/oname=$PLUGINSDIR\install-on.png" "${TAURIDIR}\windows\art\install-on.png"
    File "/oname=$PLUGINSDIR\update.png" "${TAURIDIR}\windows\art\update.png"
    File "/oname=$PLUGINSDIR\update-on.png" "${TAURIDIR}\windows\art\update-on.png"
    File "/oname=$PLUGINSDIR\again.png" "${TAURIDIR}\windows\art\again.png"
    File "/oname=$PLUGINSDIR\again-on.png" "${TAURIDIR}\windows\art\again-on.png"
    File "/oname=$PLUGINSDIR\open.png" "${TAURIDIR}\windows\art\open.png"
    File "/oname=$PLUGINSDIR\open-on.png" "${TAURIDIR}\windows\art\open-on.png"
    File "/oname=$PLUGINSDIR\done1.png" "${TAURIDIR}\windows\art\done1.png"
    File "/oname=$PLUGINSDIR\done2.png" "${TAURIDIR}\windows\art\done2.png"
    File "/oname=$PLUGINSDIR\done3.png" "${TAURIDIR}\windows\art\done3.png"
    File "/oname=$PLUGINSDIR\done4.png" "${TAURIDIR}\windows\art\done4.png"
    File "/oname=$PLUGINSDIR\done5.png" "${TAURIDIR}\windows\art\done5.png"
    File "/oname=$PLUGINSDIR\done6.png" "${TAURIDIR}\windows\art\done6.png"
  !else
    File "/oname=$PLUGINSDIR\remove.png" "${TAURIDIR}\windows\art\remove.png"
    File "/oname=$PLUGINSDIR\remove-on.png" "${TAURIDIR}\windows\art\remove-on.png"
  !endif

  System::Call 'user32::GetDpiForWindow(p $HWNDPARENT) i .s'
  Pop $LookDpi
  ${If} $LookDpi == "error"
  ${OrIf} $LookDpi = 0
    StrCpy $LookDpi 96
  ${EndIf}
  System::Call '*(i 1, p 0, i 0, i 0) p .R0'
  System::Call 'gdiplus::GdiplusStartup(*p .s, p R0, p 0)'
  Pop $LookGdi
  System::Free $R0

  ; A font that can't be loaded is replaced by one Windows has.
  System::Call 'gdi32::AddFontResourceExW(w "$PLUGINSDIR\text.ttf", i 0x10, p 0)'
  System::Call 'gdi32::AddFontResourceExW(w "$PLUGINSDIR\title.ttf", i 0x10, p 0)'
  !insertmacro LookScale -40 $R0
  System::Call 'gdi32::CreateFontW(i R0, i 0, i 0, i 0, i 400, i 0, i 0, i 0, i 1, i 0, i 0, i 5, i 0, w "Rivet Onest Heavy") p .s'
  Pop $LookTitleFont
  !insertmacro LookScale -16 $R0
  System::Call 'gdi32::CreateFontW(i R0, i 0, i 0, i 0, i 400, i 0, i 0, i 0, i 1, i 0, i 0, i 5, i 0, w "Rivet Onest") p .s'
  Pop $LookFont
  !insertmacro LookScale -13 $R0
  System::Call 'gdi32::CreateFontW(i R0, i 0, i 0, i 0, i 400, i 0, i 0, i 0, i 1, i 0, i 0, i 5, i 0, w "Rivet Onest") p .s'
  Pop $LookSmallFont

  ; A dark title bar. Older versions of Windows ignore what they don't know.
  System::Call 'dwmapi::DwmSetWindowAttribute(p $HWNDPARENT, i 20, *i 1, i 4)'
  System::Call 'dwmapi::DwmSetWindowAttribute(p $HWNDPARENT, i 35, *i 0, i 4)'
  SetCtlColors $HWNDPARENT ${INK} ${BACK}

  ; Make the inside of the window 820 by 520, around the same middle.
  System::Call '*(i, i, i, i) p .R0'
  System::Call 'user32::GetWindowRect(p $HWNDPARENT, p R0)'
  System::Call '*$R0(i .r1, i .r2, i .r3, i .r4)'
  System::Call 'user32::GetClientRect(p $HWNDPARENT, p R0)'
  System::Call '*$R0(i, i, i .r5, i .r6)'
  System::Free $R0
  !insertmacro LookScale 820 $R1
  !insertmacro LookScale 520 $R2
  IntOp $R1 $R1 + $3
  IntOp $R1 $R1 - $1
  IntOp $R1 $R1 - $5
  IntOp $R2 $R2 + $4
  IntOp $R2 $R2 - $2
  IntOp $R2 $R2 - $6
  IntOp $R3 $1 + $3
  IntOp $R3 $R3 - $R1
  IntOp $R3 $R3 / 2
  IntOp $R4 $2 + $4
  IntOp $R4 $R4 - $R2
  IntOp $R4 $R4 / 2
  System::Call 'user32::SetWindowPos(p $HWNDPARENT, p 0, i R3, i R4, i R1, i R2, i 0x14)'

  ; Put away the parts of the standard window. Back is shown again by NSIS, so it also leaves the window.
  !insertmacro LookHide 2
  !insertmacro LookHide 3
  !insertmacro LookHide 1028
  !insertmacro LookHide 1034
  !insertmacro LookHide 1035
  !insertmacro LookHide 1036
  !insertmacro LookHide 1037
  !insertmacro LookHide 1038
  !insertmacro LookHide 1039
  !insertmacro LookHide 1045
  !insertmacro LookHide 1046
  !insertmacro LookHide 1256
  GetDlgItem $R0 $HWNDPARENT 1018
  ${LookPlace} $R0 320 0 500 420

  System::Call 'user32::CreateWindowExW(i 0, w "STATIC", w "", i 0x5000000E, i 0, i 0, i 1, i 1, p $HWNDPARENT, p 0, p 0, p 0) p .s'
  Pop $LookArt
  !insertmacro LookPicture "${un}" start 320 520
  !insertmacro LookSetPicture $LookArt 0x172
  ${LookPlace} $LookArt 0 0 320 520

  GetDlgItem $LookMain $HWNDPARENT 1
  !insertmacro LookPictureButton $LookMain 360 428 420 52
FunctionEnd

Function ${un}LookEnd
  System::Call 'gdi32::RemoveFontResourceExW(w "$PLUGINSDIR\text.ttf", i 0x10, p 0)'
  System::Call 'gdi32::RemoveFontResourceExW(w "$PLUGINSDIR\title.ttf", i 0x10, p 0)'
  ${If} $LookGdi P<> 0
    System::Call 'gdiplus::GdiplusShutdown(p $LookGdi)'
  ${EndIf}
FunctionEnd

; Shows $LookButton on the big button, lighter or darker with the mouse on it.
Function ${un}LookShowButton
  StrCpy $LookFile $LookButton
  ${If} $LookHover = 1
    StrCpy $LookFile "$LookButton-on"
  ${EndIf}
  !insertmacro LookScale 420 $LookW
  !insertmacro LookScale 52 $LookH
  Call ${un}LookPicture
  !insertmacro LookSetPicture $LookMain 0xF7
  ShowWindow $LookMain ${SW_SHOW}
FunctionEnd

Function ${un}LookMouse
  System::Call '*(i, i) p .R0'
  System::Call 'user32::GetCursorPos(p R0)'
  System::Call '*$R0(i .R1, i .R2)'
  System::Free $R0
  System::Call 'user32::WindowFromPoint(i R1, i R2) p .R3'
  StrCpy $R4 0
  ${If} $R3 P= $LookMain
    StrCpy $R4 1
  ${EndIf}
  ${If} $R4 <> $LookHover
    StrCpy $LookHover $R4
    Call ${un}LookShowButton
  ${EndIf}
FunctionEnd

; Every page starts with this.
Function ${un}LookPage
  nsDialogs::Create 1018
  Pop $R0
  SetCtlColors $R0 ${INK} ${BACK}
  StrCpy $LookHover 0
  Call ${un}LookShowButton
  ${NSD_CreateTimer} ${un}LookMouse 50
FunctionEnd

Function ${un}LookFocus
  SendMessage $HWNDPARENT ${WM_NEXTDLGCTL} $LookMain 1
FunctionEnd

Function ${un}LookShowCheck
  ${If} $LookChecked = 1
    !insertmacro LookPicture "${un}" check 24 24
  ${Else}
    !insertmacro LookPicture "${un}" check-off 24 24
  ${EndIf}
  !insertmacro LookSetPicture $LookCheck 0xF7
FunctionEnd

Function ${un}LookToggle
  Pop $R0
  IntOp $LookChecked $LookChecked ^ 1
  ${If} $R0 P<> $LookCheck
    SendMessage $LookCheck ${BM_SETCHECK} $LookChecked 0
  ${EndIf}
  Call ${un}LookShowCheck
FunctionEnd

; The page with the progress bar, which the standard code fills in.
Function ${un}LookBusy
  ShowWindow $LookMain ${SW_HIDE}
  !insertmacro LookPicture "${un}" busy 320 520
  !insertmacro LookSetPicture $LookArt 0x172
  ${LookPlace} $mui.InstFilesPage 320 0 500 420
  SetCtlColors $mui.InstFilesPage ${INK} ${BACK}
  ShowWindow $mui.InstFilesPage.Log ${SW_HIDE}
  ShowWindow $mui.InstFilesPage.ShowLogButton ${SW_HIDE}

  System::Call 'user32::CreateWindowExW(i 0, w "STATIC", w "$LookFile", i 0x50000080, i 0, i 0, i 1, i 1, p $mui.InstFilesPage, p 0, p 0, p 0) p .s'
  Pop $LookPath
  SendMessage $LookPath ${WM_SETFONT} $LookTitleFont 0
  SetCtlColors $LookPath ${INK} ${BACK}
  ${LookPlace} $LookPath 40 176 430 60
  !if "${un}" == ""
    ${If} $UpdateMode = 1
    ${OrIf} $LookState == "update"
      SendMessage $LookPath ${WM_SETTEXT} 0 "STR:Updating Rivet"
    ${Else}
      SendMessage $LookPath ${WM_SETTEXT} 0 "STR:Installing Rivet"
    ${EndIf}
  !else
    SendMessage $LookPath ${WM_SETTEXT} 0 "STR:Removing Rivet"
  !endif

  SendMessage $mui.InstFilesPage.Text ${WM_SETFONT} $LookFont 0
  SetCtlColors $mui.InstFilesPage.Text ${SOFT} ${BACK}
  ${LookPlace} $mui.InstFilesPage.Text 40 274 430 72

  System::Call 'uxtheme::SetWindowTheme(p $mui.InstFilesPage.ProgressBar, w " ", w " ")'
  System::Call 'user32::SetWindowLongW(p $mui.InstFilesPage.ProgressBar, i -20, i 0)'
  SendMessage $mui.InstFilesPage.ProgressBar 0x409 0 0x384FFF
  SendMessage $mui.InstFilesPage.ProgressBar 0x2001 0 0x2D2A2A
  ${LookPlace} $mui.InstFilesPage.ProgressBar 40 246 420 8
FunctionEnd
!macroend

!macro LookHide id
  GetDlgItem $R0 $HWNDPARENT ${id}
  ${If} $R0 P<> 0
    System::Call 'user32::GetWindowLongW(p R0, i -16) i .R1'
    IntOp $R1 $R1 & 0xEFFEFFFF ; not visible, and Tab skips it
    System::Call 'user32::SetWindowLongW(p R0, i -16, i R1)'
    System::Call 'user32::SetWindowPos(p R0, p 0, i -9000, i 0, i 1, i 1, i 0x14)'
  ${EndIf}
!macroend

!insertmacro LookFunctions ""
!insertmacro LookFunctions "un."

; 1. The first page.
Function LookWelcome
  ${IfThen} $PassiveMode = 1 ${|} Abort ${|}
  ReadRegStr $ExistingVersion SHCTX "${UNINSTKEY}" "DisplayVersion"
  StrCpy $LookState new
  StrCpy $LookButton install
  ${If} $ExistingVersion != ""
    nsis_tauri_utils::SemverCompare "${VERSION}" $ExistingVersion
    Pop $VersionCompareResult
    ${If} $VersionCompareResult = 1
      StrCpy $LookState update
      StrCpy $LookButton update
    ${ElseIf} $VersionCompareResult = 0
      StrCpy $LookState again
      StrCpy $LookButton again
    ${Else}
      StrCpy $LookState older
    ${EndIf}
  ${EndIf}
  Call LookPage

  ${If} $LookState == new
    ${LookText} $R0 "Install Rivet" $LookTitleFont ${INK} 40 68 430 60
    ${LookText} $R0 "Short posts and tall clips, right on your PC." $LookFont ${SOFT} 40 128 420 50
    SendMessage $LookMain ${WM_SETTEXT} 0 "STR:Install"
  ${ElseIf} $LookState == update
    ${LookText} $R0 "Update Rivet" $LookTitleFont ${INK} 40 68 430 60
    ${LookText} $R0 "From $ExistingVersion to ${VERSION}. You stay logged in." $LookFont ${SOFT} 40 128 420 50
    SendMessage $LookMain ${WM_SETTEXT} 0 "STR:Update"
  ${ElseIf} $LookState == again
    ${LookText} $R0 "You have Rivet" $LookTitleFont ${INK} 40 68 430 60
    ${LookText} $R0 "Version ${VERSION} is on this PC. Installing it again can fix problems, and you stay logged in." $LookFont ${SOFT} 40 128 420 50
    SendMessage $LookMain ${WM_SETTEXT} 0 "STR:Install again"
  ${Else}
    ${LookText} $R0 "Install Rivet" $LookTitleFont ${INK} 40 68 430 60
    ${LookText} $R0 "This is ${VERSION}, but this PC already has the newer $ExistingVersion. It's better to keep that one." $LookFont ${SOFT} 40 128 420 50
    SendMessage $LookMain ${WM_SETTEXT} 0 "STR:Install"
  ${EndIf}

  ${LookText} $R0 "Folder" $LookSmallFont ${SOFT} 40 226 300 20
  ${LookText} $LookPath "$INSTDIR" $LookFont ${INK} 40 248 330 24
  ${NSD_AddStyle} $LookPath 0x8000 ; shortens the middle of a long path
  ${LookLink} $R0 "Change" LookFolder 396 248 64 24

  ; An update leaves the shortcuts as they are.
  StrCpy $LookChecked 0
  ${If} $LookState == new
    StrCpy $LookChecked 1
  ${ElseIf} ${FileExists} "$DESKTOP\${PRODUCTNAME}.lnk"
    StrCpy $LookChecked 1
  ${EndIf}
  ${NSD_CreateCheckBox} 0 0 1 1 "Put Rivet on the desktop"
  Pop $LookCheck
  ${NSD_AddStyle} $LookCheck 0x1000 ; looks like a button, so it can show a picture
  !insertmacro LookPictureButton $LookCheck 40 306 24 24
  SendMessage $LookCheck ${BM_SETCHECK} $LookChecked 0
  Call LookShowCheck
  ${NSD_OnClick} $LookCheck LookToggle
  ${LookText} $R0 "Put Rivet on the desktop" $LookFont ${INK} 76 307 300 24
  ${NSD_OnClick} $R0 LookToggle

  ${LookText} $R0 "Version ${VERSION}. Free and open source." $LookSmallFont ${SOFT} 40 390 420 20
  Call LookFocus
  nsDialogs::Show
FunctionEnd

Function LookFolder
  Pop $R0
  nsDialogs::SelectFolderDialog "Choose where to install Rivet" "$INSTDIR"
  Pop $R0
  ${If} $R0 != error
  ${AndIf} $R0 != ""
    ; Always a folder of its own, so removing Rivet can't touch anything else.
    StrCpy $R1 $R0 1 -1
    ${If} $R1 == "\"
      StrCpy $R0 $R0 -1
    ${EndIf}
    ${GetFileName} $R0 $R1
    ${If} $R1 != "${PRODUCTNAME}"
      StrCpy $R0 "$R0\${PRODUCTNAME}"
    ${EndIf}
    StrCpy $INSTDIR $R0
    ${NSD_SetText} $LookPath $INSTDIR
  ${EndIf}
FunctionEnd

Function LookWelcomeLeave
  ; Ask now if Rivet is open, so that "no" simply stays on this page.
  !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  ; Try the folder now instead of failing halfway.
  ClearErrors
  CreateDirectory "$INSTDIR"
  ${If} ${Errors}
    MessageBox MB_ICONEXCLAMATION|MB_OK "Rivet can't be saved in that folder. Choose another one."
    Abort
  ${EndIf}
  ${NSD_KillTimer} LookMouse
FunctionEnd

; 3. The last page. The rivet drops into place, unless Windows has animations off.
Function LookDone
  ${IfThen} $PassiveMode = 1 ${|} Abort ${|}
  StrCpy $LookButton open
  Call LookPage
  SendMessage $LookMain ${WM_SETTEXT} 0 "STR:Open Rivet"
  EnableWindow $LookMain 1
  GetDlgItem $R0 $HWNDPARENT 2 ; the X in the corner works when Cancel does
  EnableWindow $R0 1
  System::Call 'user32::GetSystemMenu(p $HWNDPARENT, i 0) p .R0'
  System::Call 'user32::EnableMenuItem(p R0, i 0xF060, i 0)'
  ${LookText} $R0 "Rivet is ready" $LookTitleFont ${INK} 40 176 430 60
  ${If} $LookChecked = 1
    ${LookText} $R0 "It's on your desktop and in the Start menu. New versions show up in the app." $LookFont ${SOFT} 40 236 420 50
  ${Else}
    ${LookText} $R0 "It's in the Start menu. New versions show up in the app." $LookFont ${SOFT} 40 236 420 50
  ${EndIf}
  ${LookLink} $R0 "Close without opening" LookClose 40 390 220 24

  StrCpy $LookOpen 1
  StrCpy $LookFrame 1
  System::Call 'user32::SystemParametersInfoW(i 0x1042, i 0, *i .R1, i 0)'
  ${If} $R1 = 0
    StrCpy $LookFrame 6
  ${EndIf}
  Call LookDrop
  Call LookFocus
  nsDialogs::Show
FunctionEnd

Function LookDrop
  ${NSD_KillTimer} LookDrop
  StrCpy $LookFile "done$LookFrame"
  !insertmacro LookScale 320 $LookW
  !insertmacro LookScale 520 $LookH
  Call LookPicture
  !insertmacro LookSetPicture $LookArt 0x172
  ${If} $LookFrame < 6
    IntOp $LookFrame $LookFrame + 1
    ${NSD_CreateTimer} LookDrop 45
  ${EndIf}
FunctionEnd

Function LookClose
  Pop $R0
  StrCpy $LookOpen 0
  SendMessage $HWNDPARENT 0x408 1 0 ; on to the end
FunctionEnd

Function LookDoneLeave
  ${NSD_KillTimer} LookMouse
  ${NSD_KillTimer} LookDrop
  ${If} $LookOpen = 1
    Call RunMainBinary
  ${EndIf}
FunctionEnd

; The uninstaller.
Function un.LookWelcome
  ${IfThen} $PassiveMode = 1 ${|} Abort ${|}
  StrCpy $LookButton remove
  StrCpy $LookChecked 0
  ${If} $DeleteAppDataCheckboxState = 1
    StrCpy $LookChecked 1
  ${EndIf}
  Call un.LookPage
  SendMessage $LookMain ${WM_SETTEXT} 0 "STR:Remove Rivet"
  ${LookText} $R0 "Remove Rivet?" $LookTitleFont ${INK} 40 68 430 60
  ${LookText} $R0 "Your account and posts stay online. Your key stays on this PC, so you can install Rivet again and carry on." $LookFont ${SOFT} 40 128 420 72
  ${LookText} $R0 "To take your key off this PC too, back it up and log out in Rivet first." $LookFont ${SOFT} 40 206 420 50
  ${NSD_CreateCheckBox} 0 0 1 1 "Also delete the posts saved for offline reading"
  Pop $LookCheck
  ${NSD_AddStyle} $LookCheck 0x1000
  !insertmacro LookPictureButton $LookCheck 40 306 24 24
  SendMessage $LookCheck ${BM_SETCHECK} $LookChecked 0
  Call un.LookShowCheck
  ${NSD_OnClick} $LookCheck un.LookToggle
  ${LookText} $R0 "Also delete the posts saved for offline reading" $LookFont ${INK} 76 307 390 24
  ${NSD_OnClick} $R0 un.LookToggle
  Call un.LookFocus
  nsDialogs::Show
FunctionEnd

Function un.LookWelcomeLeave
  !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  StrCpy $DeleteAppDataCheckboxState $LookChecked
  ${NSD_KillTimer} un.LookMouse
FunctionEnd

Function un.LookDone
  ${IfThen} $PassiveMode = 1 ${|} Abort ${|}
  !insertmacro LookPicture "un." start 320 520
  !insertmacro LookSetPicture $LookArt 0x172
  StrCpy $LookButton close
  Call un.LookPage
  SendMessage $LookMain ${WM_SETTEXT} 0 "STR:Close"
  EnableWindow $LookMain 1
  GetDlgItem $R0 $HWNDPARENT 2 ; the X in the corner works when Cancel does
  EnableWindow $R0 1
  System::Call 'user32::GetSystemMenu(p $HWNDPARENT, i 0) p .R0'
  System::Call 'user32::EnableMenuItem(p R0, i 0xF060, i 0)'
  ${LookText} $R0 "Rivet is gone" $LookTitleFont ${INK} 40 176 430 60
  ${LookText} $R0 "Thanks for trying it." $LookFont ${SOFT} 40 236 420 50
  Call un.LookFocus
  nsDialogs::Show
FunctionEnd

Function un.LookDoneLeave
  ${NSD_KillTimer} un.LookMouse
FunctionEnd
